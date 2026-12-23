use std::collections::HashMap;

use eframe::egui;
use egui_extras::{Column, TableBuilder};
use libp2p::PeerId;

use crate::{
    music, network, song,
    ui::app::{DownloadStatus, MurcottApp, SearchResult},
};

const HEADERS: [&str; 7] = [
    "Peer", "Title", "Artist", "Album", "Length", "Size", "Status",
];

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

fn render_results(
    search_results: &[SearchResult],
    local_songs: &[song::Song],
    downloads: &HashMap<String, DownloadStatus>,
    ui: &mut egui::Ui,
) -> Option<(PeerId, music::Song)> {
    let mut download_to_start = None;

    TableBuilder::new(ui)
        .id_salt("downloads_results")
        .striped(true)
        .resizable(true)
        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
        .column(Column::initial(80.0).at_least(55.0).clip(true))
        .column(Column::remainder().at_least(120.0).clip(true))
        .column(Column::initial(160.0).at_least(80.0).clip(true))
        .column(Column::initial(150.0).at_least(80.0).clip(true))
        .column(Column::exact(52.0))
        .column(Column::exact(68.0))
        .column(Column::exact(92.0))
        .header(22.0, |mut header| {
            for title in HEADERS {
                header.col(|ui| {
                    ui.strong(title);
                });
            }
        })
        .body(|body| {
            body.rows(22.0, search_results.len(), |mut row| {
                let result = &search_results[row.index()];
                let song = &result.song;
                let peer_label = if result.peer_name.is_empty() {
                    result.peer.to_string()
                } else {
                    result.peer_name.clone()
                };

                row.col(|ui| render_truncated_cell(ui, &peer_label));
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
                        download_to_start = Some((result.peer, song.clone()));
                    }
                });
            });
        });

    download_to_start
}

pub fn build(app: &mut MurcottApp, ui: &egui::Ui) {
    let mut download_to_start = None;
    let max_width = (ui.ctx().content_rect().width() - 32.0).max(520.0);

    egui::Window::new("Downloads")
        .open(&mut app.show_downloads)
        .resizable(true)
        .default_size([840.0_f32.min(max_width), 360.0])
        .min_width(520.0)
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
                    app.search_results.clear();
                    let _ = app
                        .net_tx
                        .send(network::Command::Search(app.downloads_query.clone()));
                }
            });

            ui.separator();

            if app.search_results.is_empty() {
                ui.label("No results");
            } else {
                download_to_start =
                    render_results(&app.search_results, &app.songs, &app.downloads, ui);
            }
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
