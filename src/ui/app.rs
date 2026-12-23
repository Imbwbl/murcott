use std::{collections::HashMap, env, path::PathBuf};

use eframe::egui;
use libp2p::{PeerId, identity::Keypair};
use std::collections::HashSet;
use tokio::{runtime, sync::mpsc};

use crate::{audio, music, network, song, ui};

#[derive(PartialEq, Eq)]
pub enum Repeat {
    Off,
    All,
    One,
}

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
    pub current_song: Option<song::Song>,
    pub playback_error: Option<String>,
    pub repeat: Repeat,
    pub shuffle: bool,
    pub played: HashSet<PathBuf>,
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
            current_song: None,
            playback_error: None,
            repeat: Repeat::Off,
            shuffle: false,
            played: HashSet::new(),
        }
    }

    pub fn tracks(&self) -> &[song::Song] {
        &self.songs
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
        if let Err(err) = self.audio.play_file(&song.path) {
            self.playback_error = Some(format!("{}: {err}", song.title));
            if self.audio.is_finished() {
                self.current_song = None;
                self.progress = 0.0;
            }
            return;
        }
        self.playback_error = None;
        self.current_song = Some(song);
        self.progress = 0.0;
    }

    pub fn next_song(&mut self, automatic: bool) {
        if automatic
            && self.repeat == Repeat::One
            && let Some(current) = &self.current_song
        {
            self.play(current.clone());
            return;
        }
        let wrap = !automatic || self.repeat == Repeat::All;
        let next = if self.shuffle {
            self.shuffled_index(wrap)
        } else {
            let index = self.current_index().map_or(0, |current| current + 1);
            if index < self.tracks().len() {
                Some(index)
            } else {
                wrap.then_some(0)
            }
        };
        if let Some(song) = next.and_then(|index| self.tracks().get(index)) {
            self.play(song.clone());
        } else if automatic {
            self.current_song = None;
            self.progress = 0.0;
        }
    }

    fn shuffled_index(&mut self, wrap: bool) -> Option<usize> {
        if let Some(current) = &self.current_song {
            self.played.insert(current.path.clone());
        }
        let remaining: Vec<_> = (0..self.tracks().len())
            .filter(|&index| !self.played.contains(&self.tracks()[index].path))
            .collect();
        if let Some(index) = fastrand::choice(remaining) {
            return Some(index);
        }
        self.played.clear();
        if !wrap {
            return None;
        }
        let len = self.tracks().len();
        if len > 1
            && let Some(index) = self.current_index()
        {
            return Some((index + fastrand::usize(1..len)) % len);
        }
        fastrand::choice(0..len)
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
