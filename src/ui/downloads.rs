use std::collections::HashMap;

use eframe::egui;
use egui_extras::{Column, Size, StripBuilder, TableBuilder};
use libp2p::PeerId;

use crate::{
    music, network, song,
    ui::app::{DownloadStatus, MurcottApp, RemotePeer},
};

const HEADERS: [&str; 6] = ["Title", "Artist", "Album", "Length", "Size", "Status"];

fn format_size(bytes: u64) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = 1024 * 1024;

    if bytes >= MIB {
        #[expect(clippy::cast_precision_loss)]
        let mib = bytes as f64 / MIB as f64;
        format!("{mib:.1} MB")
    } else if bytes >= KIB {
        #[expect(clippy::cast_precision_loss)]
        let kib = bytes as f64 / KIB as f64;
        format!("{kib:.1} KB")
    } else {
        format!("{bytes} B")
    }
}

fn download_fraction(received_bytes: u64, total_bytes: u64) -> f32 {
    if total_bytes == 0 {
        return 0.0;
    }
    #[expect(clippy::cast_precision_loss)]
    let fraction = (received_bytes as f32) / (total_bytes as f32);
    fraction.clamp(0.0, 1.0)
}

fn render_truncated_cell(ui: &mut egui::Ui, text: &str) {
    let response = ui.add(egui::Label::new(text).truncate());
    if !text.is_empty() {
        response.on_hover_text(text);
    }
}

fn render_status_cell(
    ui: &mut egui::Ui,
    status: Option<&DownloadStatus>,
    already_local: bool,
) -> bool {
    match status {
        Some(DownloadStatus::InProgress {
            received_bytes,
            total_bytes,
        }) => {
            ui.add(
                egui::ProgressBar::new(download_fraction(*received_bytes, *total_bytes))
                    .desired_width(82.0)
                    .show_percentage(),
            );
            false
        }
        Some(DownloadStatus::Finished) => {
            ui.label("Downloaded");
            false
        }
        Some(DownloadStatus::Failed(err)) => ui.button("Retry").on_hover_text(err).clicked(),
        None if already_local => {
            ui.label("In library");
            false
        }
        None => ui.button("Download").clicked(),
    }
}

fn render_peer_list(
    peers: &[&RemotePeer],
    selected_peer: &mut Option<PeerId>,
    ui: &mut egui::Ui,
) {
    ui.strong(format!("Peers ({})", peers.len()));
    ui.separator();

    if peers.is_empty() {
        ui.label("No peers yet");
        return;
    }

    egui::ScrollArea::vertical()
        .id_salt("downloads_peers_list")
        .show(ui, |ui| {
            for peer_info in peers {
                let is_selected = *selected_peer == Some(peer_info.peer);
                let label = format!("{} ({})", peer_info.display_name(), peer_info.songs.len());
                if ui.selectable_label(is_selected, label).clicked() {
                    *selected_peer = Some(peer_info.peer);
                }
            }
        });
}

fn render_peer_songs(
    peer_info: &RemotePeer,
    local_songs: &[song::Song],
    downloads: &HashMap<String, DownloadStatus>,
    ui: &mut egui::Ui,
) -> Option<(PeerId, music::Song)> {
    let mut download_to_start = None;

    ui.strong(format!(
        "{} — {} song(s)",
        peer_info.display_name(),
        peer_info.songs.len()
    ));
    ui.separator();

    if peer_info.songs.is_empty() {
        ui.label("No songs");
        return None;
    }

    TableBuilder::new(ui)
        .id_salt(("downloads_peer_songs", peer_info.peer))
        .striped(true)
        .resizable(true)
        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
        .column(Column::remainder().at_least(130.0).clip(true))
        .column(Column::initial(140.0).at_least(75.0).clip(true))
        .column(Column::initial(130.0).at_least(75.0).clip(true))
        .column(Column::exact(50.0))
        .column(Column::exact(66.0))
        .column(Column::exact(92.0))
        .header(22.0, |mut header| {
            for title in HEADERS {
                header.col(|ui| {
                    ui.strong(title);
                });
            }
        })
        .body(|body| {
            body.rows(22.0, peer_info.songs.len(), |mut row| {
                let song = &peer_info.songs[row.index()];

                row.col(|ui| render_truncated_cell(ui, &song.title));
                row.col(|ui| render_truncated_cell(ui, &song.artist));
                row.col(|ui| render_truncated_cell(ui, &song.album));
                row.col(|ui| {
                    ui.label(format!(
                        "{}:{:02}",
                        song.length_secs / 60,
                        song.length_secs % 60
                    ));
                });
                row.col(|ui| {
                    ui.label(format_size(song.size_bytes));
                });
                row.col(|ui| {
                    let already_local = local_songs.iter().any(|local| local.hash == song.hash);
                    if render_status_cell(ui, downloads.get(&song.hash), already_local) {
                        download_to_start = Some((peer_info.peer, song.clone()));
                    }
                });
            });
        });

    download_to_start
}

fn sorted_peers(remote_peers: &HashMap<PeerId, RemotePeer>) -> Vec<&RemotePeer> {
    let mut peers: Vec<&RemotePeer> = remote_peers.values().collect();
    peers.sort_by_key(|peer_info| {
        (
            peer_info.display_name().to_lowercase(),
            peer_info.peer.to_string(),
        )
    });
    peers
}

pub fn build(app: &mut MurcottApp, ui: &egui::Ui) {
    let mut download_to_start = None;
    let max_width = (ui.ctx().content_rect().width() - 32.0).max(580.0);

    egui::Window::new("Downloads")
        .open(&mut app.show_downloads)
        .resizable(true)
        .default_size([860.0_f32.min(max_width), 380.0])
        .min_width(580.0)
        .max_width(max_width)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading("Downloads");
                let input_response = ui.add(
                    egui::TextEdit::singleline(&mut app.downloads_query)
                        .font(egui::TextStyle::Heading),
                );
                let submitted = ui.button("Search").clicked()
                    || (input_response.lost_focus()
                        && ui.input(|input| input.key_pressed(egui::Key::Enter)));
                if submitted {
                    let _ = app
                        .net_tx
                        .send(network::Command::Search(app.downloads_query.clone()));
                }
                if ui.button("Refresh").clicked() {
                    app.downloads_query.clear();
                    let _ = app.net_tx.send(network::Command::Search(String::new()));
                }
            });

            ui.separator();

            let peers = sorted_peers(&app.remote_peers);
            let mut selected_peer = app.selected_peer;

            StripBuilder::new(ui)
                .size(Size::exact(170.0))
                .size(Size::exact(8.0))
                .size(Size::remainder())
                .horizontal(|mut strip| {
                    strip.cell(|ui| {
                        render_peer_list(&peers, &mut selected_peer, ui);
                    });
                    strip.cell(|ui| {
                        ui.separator();
                    });
                    strip.cell(|ui| {
                        if let Some(peer_info) =
                            selected_peer.and_then(|peer_id| app.remote_peers.get(&peer_id))
                        {
                            download_to_start =
                                render_peer_songs(peer_info, &app.songs, &app.downloads, ui);
                        } else if peers.is_empty() {
                            ui.label("No peers discovered yet. Click Refresh to retry.");
                        } else {
                            ui.label("Click a peer on the left to view its music.");
                        }
                    });
                });

            app.selected_peer = selected_peer;
        });

    if let Some((peer, song)) = download_to_start
        && let Some(dest_dir) = app.songs_path.clone()
    {
        app.downloads.insert(
            song.hash.clone(),
            DownloadStatus::InProgress {
                received_bytes: 0,
                total_bytes: song.size_bytes,
            },
        );
        let _ = app.net_tx.send(network::Command::Download {
            peer,
            song: Box::new(song),
            dest_dir,
        });
    }
}
