use std::time::Duration as StdDuration;

use chrono::Duration;
use eframe::egui;

use crate::{song::Song, ui::app::MurcottApp};

fn format_duration(seconds: u64) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

pub fn build(app: &mut MurcottApp, ui: &mut egui::Ui, songs: &[Song]) {
    if !app.audio.is_pause() && !app.audio.is_finished() {
        ui.ctx().request_repaint_after(StdDuration::from_millis(200));
    }

    let current = songs.get(app.current_song);
    let total_secs = current.map_or(0, |song| song.length_secs);

    egui::Panel::bottom("bottom_pannel")
        .resizable(true)
        .show(ui, |ui| {
            ui.columns(3, |columns| {
                columns[0].vertical(|ui| {
                    if let Some(song) = current {
                        ui.strong(&song.title);
                        ui.label(&song.artist);
                    }
                });

                columns[1].vertical_centered(|ui| {
                    let button_size = egui::vec2(28.0, 24.0);
                    let total_buttons_w = (5.0_f32 - 1.0_f32)
                        .mul_add(ui.spacing().item_spacing.x, 5.0 * button_size.x);

                    ui.allocate_ui_with_layout(
                        egui::vec2(total_buttons_w, button_size.y),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            let _ = ui.add_sized(button_size, egui::Button::new("🔀"));
                            if ui.add_sized(button_size, egui::Button::new("⏮")).clicked() {
                                app.prev_song();
                            }
                            let play_icon = if app.audio.is_pause() || app.audio.is_finished() {
                                "▶"
                            } else {
                                "⏸"
                            };
                            if ui
                                .add_sized(button_size, egui::Button::new(play_icon))
                                .clicked()
                            {
                                if app.audio.is_finished() {
                                    app.play_song(app.current_song);
                                } else {
                                    app.audio.pause();
                                }
                            }
                            if ui.add_sized(button_size, egui::Button::new("⏭")).clicked() {
                                app.next_song();
                            }
                            let _ = ui.add_sized(button_size, egui::Button::new("🔁"));
                        },
                    );

                    ui.horizontal(|ui| {
                        #[expect(
                            clippy::cast_possible_truncation,
                            clippy::cast_sign_loss,
                            clippy::cast_precision_loss
                        )]
                        let displayed_secs = (app.progress * total_secs as f32).round() as u64;

                        ui.label(format_duration(displayed_secs));
                        let progress_bar = ui.add(
                            egui::ProgressBar::new(app.progress)
                                .desired_height(5.0)
                                .fill(egui::Color32::LIGHT_BLUE),
                        );
                        ui.label(format_duration(total_secs));

                        let response = progress_bar
                            .interact(egui::Sense::click_and_drag())
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        if (response.clicked() || response.dragged())
                            && let Some(pos) = response.interact_pointer_pos()
                        {
                            app.progress = ((pos.x - progress_bar.rect.left())
                                / progress_bar.rect.width())
                            .clamp(0.0, 1.0);
                        } else if !app.audio.is_finished() && total_secs > 0 {
                            let elapsed_ms = app.audio.position().num_milliseconds().max(0);
                            #[expect(clippy::cast_precision_loss)]
                            let progress = (elapsed_ms as f32) / (total_secs as f32 * 1000.0);
                            app.progress = progress.clamp(0.0, 1.0);
                        }

                        if (response.clicked() || response.drag_stopped()) && total_secs > 0 {
                            #[expect(
                                clippy::cast_possible_truncation,
                                clippy::cast_precision_loss
                            )]
                            let target_ms = (app.progress * total_secs as f32 * 1000.0) as i64;
                            app.audio.seek(Duration::milliseconds(target_ms));
                        }

                        if ui.is_rect_visible(progress_bar.rect) {
                            let bar_rect = egui::Rect::from_center_size(
                                progress_bar.rect.center(),
                                egui::vec2(progress_bar.rect.width(), 5.0),
                            );
                            let painter = ui.painter();

                            if response.hovered() || response.dragged() {
                                let knob_x =
                                    bar_rect.width().mul_add(app.progress, bar_rect.left());
                                painter.circle_filled(
                                    egui::pos2(knob_x, bar_rect.center().y),
                                    6.0,
                                    egui::Color32::LIGHT_BLUE,
                                );
                            }
                        }
                    });
                });

                columns[2].with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let volume_bar = ui.add(
                        egui::ProgressBar::new(app.volume)
                            .desired_width(80.0)
                            .desired_height(5.0)
                            .fill(egui::Color32::LIGHT_BLUE),
                    );

                    let response = volume_bar
                        .interact(egui::Sense::click_and_drag())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);

                    if (response.clicked() || response.dragged())
                        && let Some(pos) = response.interact_pointer_pos()
                    {
                        app.volume = ((pos.x - volume_bar.rect.left()) / volume_bar.rect.width())
                            .clamp(0.0, 1.0);
                        app.audio.set_volume(app.volume);
                    }

                    // Optional: Scroll wheel adjustment
                    if response.hovered() {
                        let scroll = ui.input(|input| input.smooth_scroll_delta.y);
                        if scroll != 0.0 {
                            app.volume = scroll.mul_add(0.002, app.volume).clamp(0.0, 1.0);
                            app.audio.set_volume(app.volume);
                        }
                    }

                    if ui.is_rect_visible(volume_bar.rect) {
                        let bar_rect = egui::Rect::from_center_size(
                            volume_bar.rect.center(),
                            egui::vec2(volume_bar.rect.width(), 5.0),
                        );
                        let painter = ui.painter();

                        if response.hovered() || response.dragged() {
                            let knob_x = bar_rect.width().mul_add(app.volume, bar_rect.left());
                            painter.circle_filled(
                                egui::pos2(knob_x, bar_rect.center().y),
                                6.0,
                                egui::Color32::LIGHT_BLUE,
                            );
                        }
                    }

                    let icon = if app.volume == 0.0 {
                        "🔇"
                    } else if app.volume < 0.5 {
                        "🔉"
                    } else {
                        "🔊"
                    };
                    if ui.button(icon).clicked() {
                        if app.volume > 0.0 {
                            app.prev_volume = app.volume;
                            app.volume = 0.0;
                        } else {
                            app.volume = if app.prev_volume > 0.0 {
                                app.prev_volume
                            } else {
                                0.5
                            };
                        }
                        app.audio.set_volume(app.volume);
                    }
                });
            });
        });
}
