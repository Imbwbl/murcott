use std::collections::BTreeMap;

use eframe::egui;

use crate::ui::app::{MurcottApp, View};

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
            if ui
                .selectable_label(app.browser.view == View::All, "Network search")
                .clicked()
            {
                app.select_library(View::All);
            }
            let mut selected = None;
            ui.menu_button(
                format!("Online users ({})", app.browser.libraries.len()),
                |ui| {
                    if app.browser.libraries.is_empty() {
                        ui.label("No users online");
                    }
                    egui::ScrollArea::vertical()
                        .id_salt("network")
                        .max_height(180.0)
                        .show(ui, |ui| {
                            for &peer in app.browser.libraries.keys() {
                                if ui
                                    .selectable_label(
                                        app.browser.view == View::Library(peer),
                                        label(peer),
                                    )
                                    .on_hover_text(peer.to_string())
                                    .clicked()
                                {
                                    selected = Some(peer);
                                    ui.close();
                                }
                            }
                        });
                },
            );
            if let Some(peer) = selected {
                app.select_library(View::Library(peer));
            }
            ui.separator();
            if ui
                .selectable_label(app.browser.view == View::Local, "My library")
                .clicked()
            {
                app.select_library(View::Local);
            }
            if app.browser.view != View::Local {
                return;
            }
            ui.heading("Local artists");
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

pub fn label(peer: libp2p::PeerId) -> String {
    let id = peer.to_string();
    id[id.len().saturating_sub(8)..].to_owned()
}
