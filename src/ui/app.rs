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

pub struct RemotePeer {
    pub peer: PeerId,
    pub name: String,
    pub songs: Vec<music::Song>,
}

impl RemotePeer {
    pub fn display_name(&self) -> String {
        if !self.name.is_empty() {
            return self.name.clone();
        }
        let full = self.peer.to_string();
        let tail: String = full
            .chars()
            .rev()
            .take(7)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        format!("..{tail}")
    }
}

pub struct MurcottApp {
    pub welcome: bool,
    pub show_settings: bool,
    pub show_downloads: bool,
    _rt: runtime::Runtime,
    pub net_tx: mpsc::UnboundedSender<network::Command>,
    pub net_rx: mpsc::UnboundedReceiver<network::Event>,
    pub downloads_query: String,
    pub remote_peers: HashMap<PeerId, RemotePeer>,
    pub selected_peer: Option<PeerId>,
    pub downloads: HashMap<String, DownloadStatus>,
    pub songs: Vec<song::Song>,
    pub songs_path: Option<PathBuf>,
    pub keypair: Keypair,
    pub progress: f32,
    pub prev_volume: f32,
    pub volume: f32,
    pub audio: audio::AudioPlayer,
    pub current_song: usize,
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
            remote_peers: HashMap::new(),
            selected_peer: None,
            downloads: HashMap::new(),
            songs,
            songs_path,
            keypair,
            progress: 0.0,
            prev_volume: 0.0,
            volume: 0.5,
            audio,
            current_song: 0,
        }
    }

    pub fn play_song(&mut self, index: usize) {
        let Some(song) = self.songs.get(index) else {
            return;
        };
        if self.audio.play_file(&song.path).is_ok() {
            self.audio.set_volume(self.volume);
            self.current_song = index;
            self.progress = 0.0;
        }
    }

    pub fn next_song(&mut self) {
        if self.songs_path.is_none() || self.songs.is_empty() {
            return;
        }
        let next = (self.current_song + 1) % self.songs.len();
        self.play_song(next);
    }

    pub fn prev_song(&mut self) {
        if self.songs_path.is_none() || self.songs.is_empty() {
            return;
        }
        let prev = if self.current_song == 0 || self.current_song >= self.songs.len() {
            self.songs.len() - 1
        } else {
            self.current_song - 1
        };
        self.play_song(prev);
    }

    fn handle_network_events(&mut self) {
        while let Ok(event) = self.net_rx.try_recv() {
            match event {
                network::Event::SearchResults {
                    peer,
                    peer_name,
                    songs,
                } => {
                    let entry = self
                        .remote_peers
                        .entry(peer)
                        .or_insert_with(|| RemotePeer {
                            peer,
                            name: String::new(),
                            songs: Vec::new(),
                        });
                    if !peer_name.is_empty() {
                        entry.name = peer_name;
                    }
                    entry.songs = songs;
                }
                network::Event::PeerDiscovered { peer }
                | network::Event::PeerConnected { peer } => {
                    let _ = self.net_tx.send(network::Command::SearchPeer {
                        peer,
                        query: self.downloads_query.clone(),
                    });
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
                        if let Some(existing) = self
                            .songs
                            .iter_mut()
                            .find(|local| local.path == new_song.path)
                        {
                            *existing = new_song;
                        } else {
                            self.songs.push(new_song);
                        }
                        let _ = self
                            .net_tx
                            .send(network::Command::UpdateSongs(self.songs.clone()));
                    }
                }
                network::Event::DownloadFailed { hash, error } => {
                    self.downloads.insert(hash, DownloadStatus::Failed(error));
                }
            }
        }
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
        ui::bottom_pannel::build(self, ui, &self.songs.clone());
        ui::left_panel::build(ui, &self.songs.clone());
        ui::central_panel::build(self, ui, &self.songs.clone());
    }
}
