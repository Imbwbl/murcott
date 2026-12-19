use std::collections::HashMap;

use eframe::egui;
use libp2p::PeerId;

use crate::{
    music, network, song,
    ui::app::{DownloadStatus, MurcottApp},
};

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

pub fn transfers(app: &mut MurcottApp, ui: &egui::Ui) {
    if app
        .downloads
        .values()
        .all(|status| matches!(status, DownloadStatus::Finished))
    {
        return;
    }
    let mut dismiss = None;
    egui::Window::new("Transfers")
        .default_width(260.0)
        .default_pos(egui::pos2(16.0, 240.0))
        .show(ui, |ui| {
            for (hash, status) in &app.downloads {
                match status {
                    DownloadStatus::InProgress {
                        title,
                        received_bytes,
                        total_bytes,
                    } => {
                        ui.label(title);
                        ui.add(
                            egui::ProgressBar::new(download_fraction(
                                *received_bytes,
                                *total_bytes,
                            ))
                            .show_percentage(),
                        );
                    }
                    DownloadStatus::Failed(error) => {
                        ui.colored_label(ui.visuals().error_fg_color, error);
                        if ui.button("Dismiss").clicked() {
                            dismiss = Some(hash.clone());
                        }
                    }
                    DownloadStatus::Finished => {}
                }
            }
        });
    if let Some(hash) = dismiss {
        app.downloads.remove(&hash);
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
            ..
        }) => {
            ui.add(
                egui::ProgressBar::new(download_fraction(*received_bytes, *total_bytes))
                    .desired_width(90.0)
                    .show_percentage(),
            );
            false
        }
        Some(DownloadStatus::Finished) if already_local => {
            ui.label("Downloaded");
            false
        }
        _ if already_local => {
            ui.label("In library");
            false
        }
        Some(DownloadStatus::Failed(err)) => ui.button("Retry").on_hover_text(err).clicked(),
        _ => ui.button("Download").clicked(),
    }
}

fn render_results(
    search_results: &[(PeerId, music::Song)],
    local_songs: &[song::Song],
    downloads: &HashMap<String, DownloadStatus>,
    ui: &mut egui::Ui,
) -> Option<(PeerId, music::Song)> {
    let mut download_to_start = None;

    egui::ScrollArea::vertical()
        .max_height(300.0)
        .show(ui, |ui| {
            egui::Grid::new("downloads_results")
                .striped(true)
                .show(ui, |ui| {
                    ui.strong("Title");
                    ui.strong("Artist");
                    ui.strong("Album");
                    ui.strong("Length");
                    ui.strong("Size");
                    ui.strong("Status");
                    ui.end_row();

                    for (peer, song) in search_results {
                        ui.label(&song.title);
                        ui.label(&song.artist);
                        ui.label(&song.album);
                        ui.label(format!(
                            "{}:{:02}",
                            song.length_secs / 60,
                            song.length_secs % 60
                        ));
                        ui.label(format_size(song.size_bytes));

                        let already_local = local_songs.iter().any(|local| local.hash == song.hash);
                        if render_status_cell(ui, downloads.get(&song.hash), already_local) {
                            download_to_start = Some((*peer, song.clone()));
                        }
                        ui.end_row();
                    }
                });
        });

    download_to_start
}

pub fn build(app: &mut MurcottApp, ui: &egui::Ui) {
    let mut download_to_start = None;

    egui::Window::new("Downloads")
        .open(&mut app.show_downloads)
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
                title: song.title.clone(),
                received_bytes: 0,
                total_bytes: song.size_bytes,
            },
        );
        let hash = song.hash.clone();
        let sent = app.net_tx.send(network::Command::Download {
            peer,
            song: Box::new(song),
            dest_dir,
        });
        if sent.is_err() {
            app.downloads
                .insert(hash, DownloadStatus::Failed("Network unavailable".into()));
        }
    }
}
