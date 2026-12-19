use std::{collections::HashMap, env, path::PathBuf};

use eframe::egui;
use libp2p::{PeerId, identity::Keypair};
use tokio::{runtime, sync::mpsc};

use crate::{audio, music, network, song, ui};

pub enum DownloadStatus {
    InProgress {
        received_bytes: u64,
        total_bytes: u64,
    },
    Finished,
    Failed(String),
}

pub struct MurcottApp {
    pub welcome: bool,
    pub show_settings: bool,
    pub show_downloads: bool,
    _rt: runtime::Runtime,
    pub net_tx: mpsc::UnboundedSender<network::Command>,
    pub net_rx: mpsc::UnboundedReceiver<network::Event>,
    pub downloads_query: String,
    pub search_results: Vec<(PeerId, music::Song)>,
    pub downloads: HashMap<String, DownloadStatus>,
    pub songs: Vec<song::Song>,
    pub playlist: Vec<song::Song>,
    pub show_playlist: bool,
    pub songs_path: Option<PathBuf>,
    pub keypair: Keypair,
    pub progress: f32,
    pub prev_volume: f32,
    pub volume: f32,
    pub audio: audio::AudioPlayer,
    pub current_song: Option<song::Song>,
}

impl MurcottApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        // Customize egui here with cc.egui_ctx.set_fonts and cc.egui_ctx.set_global_style.
        // Restore app state using cc.storage (requires the "persistence" feature).
        // Use the cc.gl (a glow::Context) to create graphics shaders and buffers that you can use
        // for e.g. egui::PaintCallback.
        let rt = runtime::Runtime::new().expect("Failed to create the tokio runtime");
        let songs_path: Option<PathBuf> = env::var_os("MURCOTT_SONGS_PATH")
            .map(PathBuf::from)
            .or_else(|| {
                cc.storage
                    .and_then(|storage| eframe::get_value(storage, "murcott.songs_path"))
            });
        let songs = songs_path
            .as_ref()
            .map_or_else(Vec::new, |path| song::get_songs(path.as_path()));

        let keypair = cc
            .storage
            .and_then(|storage| eframe::get_value::<Vec<u8>>(storage, "murcott.keypair"))
            .and_then(|bytes| Keypair::from_protobuf_encoding(&bytes).ok())
            .unwrap_or_else(Keypair::generate_ed25519);

        let audio = audio::AudioPlayer::new();
        audio.set_volume(0.5);

        let (net_tx, cmd_rx) = mpsc::unbounded_channel();
        let (event_tx, net_rx) = mpsc::unbounded_channel();
        let egui_ctx = cc.egui_ctx.clone();

        let songs_clone = songs.clone();
        let keypair_clone = keypair.clone();
        rt.spawn(async move {
            if let Err(err) =
                network::network(songs_clone, keypair_clone, cmd_rx, event_tx, egui_ctx).await
            {
                eprintln!("Network error: {err:#}");
            }
        });

        Self {
            welcome: false,
            show_settings: false,
            show_downloads: false,
            _rt: rt,
            net_tx,
            net_rx,
            downloads_query: String::new(),
            search_results: Vec::new(),
            downloads: HashMap::new(),
            songs,
            playlist: Vec::new(),
            show_playlist: false,
            songs_path,
            keypair,
            progress: 0.0,
            prev_volume: 0.0,
            volume: 0.5,
            audio,
            current_song: None,
        }
    }

    pub fn tracks(&self) -> &[song::Song] {
        if self.playlist.is_empty() {
            &self.songs
        } else {
            &self.playlist
        }
    }

    pub fn add_to_playlist(&mut self, song: song::Song) {
        if !self.playlist.iter().any(|entry| entry.path == song.path) {
            self.playlist.push(song);
        }
        self.show_playlist = true;
    }

    pub fn current_index(&self) -> Option<usize> {
        let current = self.current_song.as_ref()?;
        self.tracks()
            .iter()
            .position(|song| song.path == current.path)
    }

    pub fn play_song(&mut self, index: usize) {
        if let Some(song) = self.songs.get(index) {
            self.play(song.clone());
        }
    }

    pub fn play(&mut self, song: song::Song) {
        if self.audio.play_file(&song.path).is_ok() {
            self.audio.set_volume(self.volume);
            self.current_song = Some(song);
            self.progress = 0.0;
        }
    }

    pub fn next_song(&mut self) {
        let tracks = self.tracks();
        if !tracks.is_empty() {
            let next = self
                .current_index()
                .map_or(0, |index| (index + 1) % tracks.len());
            self.play(tracks[next].clone());
        }
    }

    pub fn prev_song(&mut self) {
        let tracks = self.tracks();
        if !tracks.is_empty() {
            let prev = self
                .current_index()
                .unwrap_or(0)
                .checked_sub(1)
                .unwrap_or(tracks.len() - 1);
            self.play(tracks[prev].clone());
        }
    }

    fn handle_network_events(&mut self) {
        while let Ok(event) = self.net_rx.try_recv() {
            match event {
                network::Event::SearchResults { peer, songs } => {
                    for song in songs {
                        self.search_results.push((peer, song));
                    }
                }
                network::Event::DownloadProgress {
                    hash,
                    received_bytes,
                    total_bytes,
                } => {
                    self.downloads.insert(
                        hash,
                        DownloadStatus::InProgress {
                            received_bytes,
                            total_bytes,
                        },
                    );
                }
                network::Event::DownloadFinished { hash, path } => {
                    self.downloads.insert(hash, DownloadStatus::Finished);
                    if let Some(new_song) = song::parse_song(&path) {
                        self.add_song(new_song);
                    }
                }
                network::Event::DownloadFailed { hash, error } => {
                    self.downloads.insert(hash, DownloadStatus::Failed(error));
                }
            }
        }
    }

    pub fn add_song(&mut self, song: song::Song) {
        if let Some(existing) = self.songs.iter_mut().find(|local| local.path == song.path) {
            *existing = song;
        } else {
            self.songs.push(song);
        }
        self.library_changed();
    }

    pub fn library_changed(&self) {
        let _ = self
            .net_tx
            .send(network::Command::UpdateSongs(self.songs.clone()));
    }
}

impl eframe::App for MurcottApp {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        if let Some(path) = &self.songs_path {
            eframe::set_value(storage, "murcott.songs_path", path);
        }
        if let Ok(bytes) = self.keypair.to_protobuf_encoding() {
            eframe::set_value(storage, "murcott.keypair", &bytes);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.handle_network_events();

        if self.songs_path.is_none() {
            self.welcome = true;
            ui::welcome::build(self, ui);
            return;
        }
        ui::settings::build(self, ui);
        ui::downloads::build(self, ui);
        ui::top_panel::build(self, ui);
        ui::bottom_pannel::build(self, ui);
        ui::left_panel::build(ui, self);
        ui::central_panel::build(self, ui);
    }
}
