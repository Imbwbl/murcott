use std::collections::{BTreeMap, HashSet};

use eframe::egui;
use egui_extras::Column;

struct Song {
    track: u32,
    title: &'static str,
    artist: &'static str,
    album: &'static str,
    length: &'static str,
    filename: &'static str,
}

fn main() {
    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size(egui::Vec2::new(1080.0, 540.0)),
        ..Default::default()
    };
    let _ = eframe::run_native(
        "murcott",
        native_options,
        Box::new(|cc| Ok(Box::new(MurcottApp::new(cc)))),
    );
}

#[derive(Default, PartialEq, Eq)]
pub enum TreeSelection {
    #[default]
    Songs,
    Artist(String),
    Album { artist: String, album: String },
}

#[derive(Default)]
struct MurcottApp {
    progress: f32,
    prev_volume: f32,
    volume: f32,
    selected_rows: HashSet<usize>,
    selection_anchor: Option<usize>,
    tree_selection: TreeSelection,
}

impl MurcottApp {
    fn new(_cc: &eframe::CreationContext<'_>) -> Self {
        // Customize egui here with cc.egui_ctx.set_fonts and cc.egui_ctx.set_global_style.
        // Restore app state using cc.storage (requires the "persistence" feature).
        // Use the cc.gl (a glow::Context) to create graphics shaders and buffers that you can use
        // for e.g. egui::PaintCallback.
        Self::default()
    }

    fn handle_song_click(&mut self, song_idx: usize, modifiers: egui::Modifiers) {
        if modifiers.shift {
            if let Some(anchor) = self.selection_anchor {
                let (start, end) = if anchor <= song_idx {
                    (anchor, song_idx)
                } else {
                    (song_idx, anchor)
                };

                if !modifiers.command {
                    self.selected_rows.clear();
                }
                self.selected_rows.extend(start..=end);
            } else {
                self.selected_rows.insert(song_idx);
                self.selection_anchor = Some(song_idx);
            }
        } else if modifiers.command {
            if !self.selected_rows.remove(&song_idx) {
                self.selected_rows.insert(song_idx);
            }
            self.selection_anchor = Some(song_idx);
        } else {
            self.selected_rows.clear();
            self.selected_rows.insert(song_idx);
            self.selection_anchor = Some(song_idx);
        }
    }
}

impl eframe::App for MurcottApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let headers = ["Track", "Title", "Artist", "Album", "Length", "Filename"];

        let songs = [
            Song {
                track: 1,
                title: "Prélude",
                artist: "Claude Debussy",
                album: "Suite bergamasque",
                length: "4:10",
                filename: "01 Prélude.ogg",
            },
            Song {
                track: 2,
                title: "Menuet",
                artist: "Claude Debussy",
                album: "Suite bergamasque",
                length: "4:50",
                filename: "02 Menuet.ogg",
            },
            Song {
                track: 3,
                title: "Clair de lune",
                artist: "Claude Debussy",
                album: "Suite bergamasque",
                length: "5:00",
                filename: "03 Clair de lune.ogg",
            },
            Song {
                track: 4,
                title: "Passepied",
                artist: "Claude Debussy",
                album: "Suite bergamasque",
                length: "3:50",
                filename: "04 Passepied.ogg",
            },
            Song {
                track: 1,
                title: "Gymnopédie No. 1",
                artist: "Erik Satie",
                album: "Gymnopédies",
                length: "3:20",
                filename: "01 Gymnopédie No. 1.ogg",
            },
            Song {
                track: 2,
                title: "Gymnopédie No. 2",
                artist: "Erik Satie",
                album: "Gymnopédies",
                length: "2:40",
                filename: "02 Gymnopédie No. 2.ogg",
            },
            Song {
                track: 3,
                title: "Gymnopédie No. 3",
                artist: "Erik Satie",
                album: "Gymnopédies",
                length: "2:30",
                filename: "03 Gymnopédie No. 3.ogg",
            },
            Song {
                track: 1,
                title: "Nocturne in B-flat minor, Op. 9 No. 1",
                artist: "Frédéric Chopin",
                album: "Nocturnes, Op. 9",
                length: "5:30",
                filename: "01 Nocturne in B-flat minor.ogg",
            },
            Song {
                track: 2,
                title: "Nocturne in E-flat major, Op. 9 No. 2",
                artist: "Frédéric Chopin",
                album: "Nocturnes, Op. 9",
                length: "4:30",
                filename: "02 Nocturne in E-flat major.ogg",
            },
            Song {
                track: 3,
                title: "Nocturne in B major, Op. 9 No. 3",
                artist: "Frédéric Chopin",
                album: "Nocturnes, Op. 9",
                length: "6:40",
                filename: "03 Nocturne in B major.ogg",
            },
            Song {
                track: 1,
                title: "Aria",
                artist: "Johann Sebastian Bach",
                album: "Goldberg Variations",
                length: "4:00",
                filename: "01 Aria.ogg",
            },
            Song {
                track: 2,
                title: "Variatio 1",
                artist: "Johann Sebastian Bach",
                album: "Goldberg Variations",
                length: "1:50",
                filename: "02 Variatio 1.ogg",
            },
            Song {
                track: 3,
                title: "Variatio 2",
                artist: "Johann Sebastian Bach",
                album: "Goldberg Variations",
                length: "1:40",
                filename: "03 Variatio 2.ogg",
            },
        ];

        egui::Panel::bottom("bottom_pannel")
            .resizable(true)
            .show(ui, |ui| {
                ui.columns(3, |columns| {
                    columns[0].vertical(|ui| {
                        ui.strong(songs[0].title);
                        ui.label(songs[0].artist);
                    });

                    /*columns[1].vertical_centered(|ui| {
                        ui.horizontal(|ui| {
                            let _ = ui.button("shuffle");
                            let _ = ui.button("backward");
                            let _ = ui.button("play");
                            let _ = ui.button("forward");
                            let _ = ui.button("loop");
                        });
                    });
                    columns[1].vertical_centered( |ui| {
                        ui.horizontal(|ui| {
                            ui.label("2:07");
                            ui.add(
                                egui::ProgressBar::new(0.5)
                                    //.desired_width(100.0)
                                    .desired_height(5.0)
                                    .fill(egui::Color32::WHITE),
                            );
                            ui.label("3:29");
                    }   );
                    });*/

                    columns[1].vertical_centered(|ui| {
                        let button_size = egui::vec2(28.0, 24.0);
                        let total_buttons_w = (5.0_f32 - 1.0_f32)
                            .mul_add(ui.spacing().item_spacing.x, 5.0 * button_size.x);

                        ui.allocate_ui_with_layout(
                            egui::vec2(total_buttons_w, button_size.y),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                let _ = ui.add_sized(button_size, egui::Button::new("🔀"));
                                let _ = ui.add_sized(button_size, egui::Button::new("⏮"));
                                let _ = ui.add_sized(button_size, egui::Button::new("⏯"));
                                let _ = ui.add_sized(button_size, egui::Button::new("⏭"));
                                let _ = ui.add_sized(button_size, egui::Button::new("🔁"));
                            },
                        );

                        ui.horizontal(|ui| {
                            ui.label("2:07");
                            let progress_bar = ui.add(
                                egui::ProgressBar::new(self.progress)
                                    .desired_height(5.0)
                                    .fill(egui::Color32::WHITE),
                            );
                            ui.label("3:29");

                            let response = progress_bar
                                .interact(egui::Sense::click_and_drag())
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            if (response.clicked() || response.dragged())
                                && let Some(pos) = response.interact_pointer_pos()
                            {
                                self.progress = ((pos.x - progress_bar.rect.left())
                                    / progress_bar.rect.width())
                                .clamp(0.0, 1.0);
                                // TODO: set_sound_to();
                            }

                            if ui.is_rect_visible(progress_bar.rect) {
                                let bar_rect = egui::Rect::from_center_size(
                                    progress_bar.rect.center(),
                                    egui::vec2(progress_bar.rect.width(), 5.0),
                                );
                                let painter = ui.painter();

                                if response.hovered() || response.dragged() {
                                    let knob_x =
                                        bar_rect.width().mul_add(self.progress, bar_rect.left());
                                    painter.circle_filled(
                                        egui::pos2(knob_x, bar_rect.center().y),
                                        6.0,
                                        egui::Color32::WHITE,
                                    );
                                }
                            }
                        });
                    });

                    columns[2].with_layout(
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            let volume_bar = ui.add(
                                egui::ProgressBar::new(self.volume)
                                    .desired_width(80.0)
                                    .desired_height(5.0)
                                    .fill(egui::Color32::WHITE),
                            );

                            let response = volume_bar
                                .interact(egui::Sense::click_and_drag())
                                .on_hover_cursor(egui::CursorIcon::PointingHand);

                            if (response.clicked() || response.dragged())
                                && let Some(pos) = response.interact_pointer_pos()
                            {
                                self.volume = ((pos.x - volume_bar.rect.left())
                                    / volume_bar.rect.width())
                                .clamp(0.0, 1.0);
                                // TODO: audio_sink.set_volume(self.volume);
                            }

                            // Optional: Scroll wheel adjustment
                            if response.hovered() {
                                let scroll = ui.input(|i| i.smooth_scroll_delta.y);
                                if scroll != 0.0 {
                                    self.volume =
                                        scroll.mul_add(0.002, self.volume).clamp(0.0, 1.0);
                                    // TODO: audio_sink.set_volume(self.volume);
                                }
                            }

                            if ui.is_rect_visible(volume_bar.rect) {
                                let bar_rect = egui::Rect::from_center_size(
                                    volume_bar.rect.center(),
                                    egui::vec2(volume_bar.rect.width(), 5.0),
                                );
                                let painter = ui.painter();

                                if response.hovered() || response.dragged() {
                                    let knob_x =
                                        bar_rect.width().mul_add(self.volume, bar_rect.left());
                                    painter.circle_filled(
                                        egui::pos2(knob_x, bar_rect.center().y),
                                        6.0,
                                        egui::Color32::WHITE,
                                    );
                                }
                            }

                            let icon = if self.volume == 0.0 {
                                "🔇"
                            } else if self.volume < 0.5 {
                                "🔉"
                            } else {
                                "🔊"
                            };
                            if ui.button(icon).clicked() {
                                if self.volume > 0.0 {
                                    self.prev_volume = self.volume;
                                    self.volume = 0.0;
                                } else {
                                    self.volume = if self.prev_volume > 0.0 {
                                        self.prev_volume
                                    } else {
                                        0.5
                                    };
                                }
                                // TODO: audio_sink.set_volume(self.volume);
                            }
                        },
                    );
                });
            });

        let mut library: BTreeMap<&str, BTreeMap<&str, Vec<(usize, &Song)>>> = BTreeMap::new();
        for (idx, song) in songs.iter().enumerate() {
            library
                .entry(song.artist)
                .or_default()
                .entry(song.album)
                .or_default()
                .push((idx, song));
        }

        egui::Panel::left("left_pannel")
            .resizable(false)
            .show(ui, |ui| {
                ui.heading("Library");
                for (artist, albums) in &library {
                    let artist_id = ui.make_persistent_id(*artist);
                    let is_artist_selected = matches!(
                        &self.tree_selection,
                        TreeSelection::Artist(a) if a == *artist
                    );

                    egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), artist_id, false)
                        .show_header(ui, |ui| {
                            if ui.selectable_label(is_artist_selected, *artist).clicked() {
                                self.tree_selection = TreeSelection::Artist((*artist).to_string());

                                // Select all tracks by this artist in the right-hand table
                                self.selected_rows.clear();
                                for tracks in albums.values() {
                                    for &(song_idx, _) in tracks {
                                        self.selected_rows.insert(song_idx);
                                    }
                                }
                                self.selection_anchor = albums
                                    .values()
                                    .next()
                                    .and_then(|tracks| tracks.first())
                                    .map(|&(idx, _)| idx);
                            }
                        })
                        .body(|ui| {
                            for (album, tracks) in albums {
                                let album_id = ui.make_persistent_id((*artist, *album));
                                let is_album_selected = matches!(
                                    &self.tree_selection,
                                    TreeSelection::Album { artist: a, album: al } if a == *artist && al == *album
                                );

                                egui::collapsing_header::CollapsingState::load_with_default_open(
                                    ui.ctx(),
                                    album_id,
                                    false,
                                )
                                .show_header(ui, |ui| {
                                    if ui.selectable_label(is_album_selected, *album).clicked() {
                                        self.tree_selection = TreeSelection::Album {
                                            artist: (*artist).to_string(),
                                            album: (*album).to_string(),
                                        };

                                        // Select all tracks in this album in the right-hand table
                                        self.selected_rows.clear();
                                        for &(song_idx, _) in tracks {
                                            self.selected_rows.insert(song_idx);
                                        }
                                        self.selection_anchor = tracks.first().map(|&(idx, _)| idx);
                                    }
                                })
                                .body(|ui| {
                                    for &(song_idx, song) in tracks {
                                        let label = format!("{}. {}", song.track, song.title);
                                        let is_song_selected = self.tree_selection == TreeSelection::Songs
                                            && self.selected_rows.contains(&song_idx);

                                        if ui.selectable_label(is_song_selected, label).clicked() {
                                            self.tree_selection = TreeSelection::Songs;
                                            let modifiers = ui.input(|i| i.modifiers);
                                            self.handle_song_click(song_idx, modifiers);
                                        }
                                    }
                                });
                            }
                        });
                }
            });

        egui::CentralPanel::default().show(ui, |ui| {
            ui.scope(|ui| {
                ui.style_mut().interaction.selectable_labels = false;
                egui_extras::TableBuilder::new(ui)
                    .id_salt("songs_panel")
                    .striped(true)
                    .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                    .sense(egui::Sense::click())
                    .column(Column::auto().resizable(true))
                    .column(Column::auto().resizable(true))
                    .column(Column::auto().resizable(true))
                    .column(Column::auto().resizable(true))
                    .column(Column::auto().resizable(true))
                    .column(Column::auto().resizable(true))
                    .header(20.0, |mut header| {
                        for header_name in headers {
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

                            row.set_selected(self.selected_rows.contains(&row_index));

                            row.col(|ui| {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.label(song.track.to_string());
                                    },
                                );
                            });
                            row.col(|ui| {
                                ui.label(song.title);
                            });
                            row.col(|ui| {
                                ui.label(song.artist);
                            });
                            row.col(|ui| {
                                ui.label(song.album);
                            });
                            row.col(|ui| {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.label(song.length);
                                    },
                                );
                            });
                            row.col(|ui| {
                                ui.label(song.filename);
                            });

                            let response = row.response();
                            if response.clicked() {
                                let modifiers = response.ctx.input(|i| i.modifiers);

                                if modifiers.shift {
                                    if let Some(anchor) = self.selection_anchor {
                                        let (start, end) = if anchor <= row_index {
                                            (anchor, row_index)
                                        } else {
                                            (row_index, anchor)
                                        };

                                        // Standard desktop behavior: replace selection with range unless Ctrl/Cmd is also held
                                        if !modifiers.command {
                                            self.selected_rows.clear();
                                        }
                                        self.selected_rows.extend(start..=end);
                                    } else {
                                        self.selected_rows.insert(row_index);
                                        self.selection_anchor = Some(row_index);
                                    }
                                } else if modifiers.command {
                                    // Toggle individual row
                                    if !self.selected_rows.remove(&row_index) {
                                        self.selected_rows.insert(row_index);
                                    }
                                    self.selection_anchor = Some(row_index);
                                } else {
                                    // Normal single click
                                    self.selected_rows.clear();
                                    self.selected_rows.insert(row_index);
                                    self.selection_anchor = Some(row_index);
                                }
                            }
                        });
                    });
            });
        });
    }
}
