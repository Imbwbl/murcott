use std::{
    collections::{HashMap, HashSet},
    ffi::OsStr,
    fs,
    io::{Read as _, Seek as _, SeekFrom, Write as _},
    path::{Path, PathBuf},
};

use eframe::egui;
use libp2p::{
    PeerId, StreamProtocol, Swarm, SwarmBuilder,
    futures::StreamExt as _,
    identity::Keypair,
    mdns::{self, tokio::Behaviour as MdnsBehaviour},
    ping,
    request_response::{
        self, OutboundFailure, OutboundRequestId, ProtocolSupport, ResponseChannel, cbor,
    },
    swarm::{NetworkBehaviour, SwarmEvent},
};
use tokio::sync::mpsc;

use crate::{
    music,
    song::{Song as FileSong, search_songs},
};

const PROTOCOL: StreamProtocol = StreamProtocol::new("/murcott/music/1.0.0");
const CHUNK_SIZE: u64 = 256 * 1024;

#[expect(
    unreachable_code,
    reason = "libp2p generates unreachable branches for the mDNS dummy handler"
)]
mod behaviour {
    use super::*;

    #[derive(NetworkBehaviour)]
    pub(super) struct Behaviour {
        pub(super) ping: ping::Behaviour,
        pub(super) mdns: MdnsBehaviour,
        pub(super) request_response: cbor::Behaviour<music::Request, music::Response>,
    }
}
use behaviour::{Behaviour, BehaviourEvent};

impl Behaviour {
    fn new(peer_id: PeerId) -> anyhow::Result<Self> {
        Ok(Self {
            ping: ping::Behaviour::default(),
            mdns: MdnsBehaviour::new(mdns::Config::default(), peer_id)?,
            request_response: cbor::Behaviour::new(
                [(PROTOCOL, ProtocolSupport::Full)],
                request_response::Config::default(),
            ),
        })
    }
}

pub enum Command {
    Search {
        peer: PeerId,
        query: String,
        generation: u64,
    },
    UpdateSongs(Vec<FileSong>),
    Download {
        peer: PeerId,
        song: Box<music::Song>,
        dest_dir: PathBuf,
    },
}

pub enum Event {
    LibraryAvailable(PeerId),
    LibraryRemoved(PeerId),
    SearchFailed {
        generation: u64,
        error: String,
    },
    SearchResults {
        generation: u64,
        peer: PeerId,
        songs: Vec<music::Song>,
    },
    DownloadProgress {
        hash: String,
        received_bytes: u64,
        total_bytes: u64,
    },
    DownloadFinished {
        hash: String,
        path: PathBuf,
    },
    DownloadFailed {
        hash: String,
        error: String,
    },
}

struct ActiveDownload {
    peer: PeerId,
    song: music::Song,
    chunk_index: u32,
    temp_path: PathBuf,
    final_path: PathBuf,
    file: fs::File,
    hasher: blake3::Hasher,
    received_bytes: u64,
}

impl ActiveDownload {
    fn start(peer: PeerId, song: music::Song, dest_dir: &Path) -> anyhow::Result<Self> {
        let file_name = sanitize_file_name(&song.file_name)?;
        fs::create_dir_all(dest_dir)?;

        let final_path = unique_dest_path(dest_dir, &file_name);
        let temp_path = temp_part_path(dest_dir, &file_name, &song.hash);
        let file = fs::File::create(&temp_path)?;

        Ok(Self {
            peer,
            song,
            chunk_index: 0,
            temp_path,
            final_path,
            file,
            hasher: blake3::Hasher::new(),
            received_bytes: 0,
        })
    }

    fn write_chunk(&mut self, data: &[u8]) -> anyhow::Result<()> {
        self.file.write_all(data)?;
        self.hasher.update(data);
        let chunk_len = u64::try_from(data.len())?;
        self.received_bytes = self.received_bytes.saturating_add(chunk_len);
        Ok(())
    }

    fn finish(self) -> anyhow::Result<PathBuf> {
        let Self {
            song,
            temp_path,
            final_path,
            mut file,
            hasher,
            ..
        } = self;

        if let Err(err) = file.flush() {
            drop(file);
            let _ = fs::remove_file(&temp_path);
            return Err(err.into());
        }
        drop(file);

        let actual_hash = hasher.finalize().to_hex().to_string();
        if actual_hash != song.hash {
            let _ = fs::remove_file(&temp_path);
            anyhow::bail!("Integrity check failed for {}", song.file_name);
        }

        let target_path = if final_path.exists()
            && let (Some(parent), Some(name)) = (
                final_path.parent(),
                final_path.file_name().and_then(OsStr::to_str),
            ) {
            unique_dest_path(parent, name)
        } else {
            final_path
        };

        if let Err(err) = fs::rename(&temp_path, &target_path) {
            let _ = fs::remove_file(&temp_path);
            return Err(err.into());
        }

        Ok(target_path)
    }

    fn abort(self) {
        let Self {
            temp_path, file, ..
        } = self;
        drop(file);
        let _ = fs::remove_file(temp_path);
    }
}

struct NetworkState {
    songs: Vec<FileSong>,
    probes: HashMap<OutboundRequestId, PeerId>,
    libraries: HashSet<PeerId>,
    search: Option<(OutboundRequestId, u64)>,
    downloads: HashMap<OutboundRequestId, ActiveDownload>,
    event_tx: mpsc::UnboundedSender<Event>,
    egui_ctx: egui::Context,
}

impl NetworkState {
    fn take_search(&mut self, id: OutboundRequestId) -> Option<u64> {
        if self.search?.0 != id {
            return None;
        }
        self.search.take().map(|(_, generation)| generation)
    }

    fn emit(&self, event: Event) {
        let _ = self.event_tx.send(event);
        self.egui_ctx.request_repaint();
    }

    fn is_downloading(&self, hash: &str) -> bool {
        self.downloads
            .values()
            .any(|download| download.song.hash == hash)
    }
}

fn sanitize_file_name(raw_name: &str) -> anyhow::Result<String> {
    let candidate = raw_name.rsplit(['/', '\\']).next().unwrap_or_default();
    let clean = Path::new(candidate)
        .file_name()
        .and_then(OsStr::to_str)
        .filter(|name| !name.is_empty())
        .ok_or_else(|| anyhow::anyhow!("Invalid file name: {raw_name}"))?;
    Ok(clean.to_string())
}

fn unique_dest_path(dest_dir: &Path, file_name: &str) -> PathBuf {
    let initial = dest_dir.join(file_name);
    if !initial.exists() {
        return initial;
    }

    let path = Path::new(file_name);
    let stem = path
        .file_stem()
        .and_then(OsStr::to_str)
        .unwrap_or(file_name);
    let extension = path.extension().and_then(OsStr::to_str);

    for suffix in 1_u32.. {
        let candidate_name = extension.map_or_else(
            || format!("{stem} ({suffix})"),
            |ext| format!("{stem} ({suffix}).{ext}"),
        );
        let candidate = dest_dir.join(candidate_name);
        if !candidate.exists() {
            return candidate;
        }
    }

    initial
}

fn temp_part_path(dest_dir: &Path, file_name: &str, hash: &str) -> PathBuf {
    let short_hash: String = hash.chars().take(8).collect();
    dest_dir.join(format!("{file_name}.{short_hash}.part"))
}

fn read_song_chunk(path: &Path, chunk_index: u32) -> anyhow::Result<(Vec<u8>, bool)> {
    let mut file = fs::File::open(path)?;
    let file_size = file.metadata()?.len();
    let offset = u64::from(chunk_index)
        .checked_mul(CHUNK_SIZE)
        .ok_or_else(|| anyhow::anyhow!("Chunk offset overflow"))?;

    if offset >= file_size {
        return Ok((Vec::new(), true));
    }

    file.seek(SeekFrom::Start(offset))?;
    let remaining = file_size - offset;
    let to_read = remaining.min(CHUNK_SIZE);
    let capacity = usize::try_from(to_read)?;
    let mut data = Vec::with_capacity(capacity);
    file.take(to_read).read_to_end(&mut data)?;

    let bytes_read = u64::try_from(data.len())?;
    let is_last = data.len() < capacity || offset.saturating_add(bytes_read) >= file_size;
    Ok((data, is_last))
}

fn send_music_chunk_request(
    swarm: &mut Swarm<Behaviour>,
    peer: &PeerId,
    song: music::Song,
    chunk_index: u32,
) -> OutboundRequestId {
    let music_request = music::MusicRequest {
        song: Some(song),
        chunk_index,
    };
    let request = music::Request {
        body: Some(music::request::Body::MusicRequest(music_request)),
    };
    swarm
        .behaviour_mut()
        .request_response
        .send_request(peer, request)
}

fn build_swarm(keypair: Keypair) -> anyhow::Result<Swarm<Behaviour>> {
    let mut swarm = SwarmBuilder::with_existing_identity(keypair)
        .with_tokio()
        .with_quic()
        .with_behaviour(|key| {
            Behaviour::new(key.public().to_peer_id()).expect("Failed to build behaviour")
        })?
        .build();
    swarm.listen_on("/ip4/0.0.0.0/udp/0/quic-v1".parse()?)?;
    Ok(swarm)
}

fn handle_event(
    swarm: &mut Swarm<Behaviour>,
    event: SwarmEvent<BehaviourEvent>,
    state: &mut NetworkState,
) {
    match event {
        SwarmEvent::Behaviour(BehaviourEvent::Mdns(mdns::Event::Discovered(list))) => {
            for (peer_id, _multiaddr) in list {
                println!("Nouveau pair découvert : {peer_id}");
                if !state.libraries.contains(&peer_id)
                    && !state.probes.values().any(|id| *id == peer_id)
                {
                    let id = request_catalogue(swarm, &peer_id, String::new(), Some(true));
                    state.probes.insert(id, peer_id);
                }
            }
        }
        SwarmEvent::Behaviour(BehaviourEvent::Mdns(mdns::Event::Expired(list))) => {
            for (peer_id, _multiaddr) in list {
                if swarm
                    .behaviour()
                    .mdns
                    .discovered_nodes()
                    .any(|id| *id == peer_id)
                {
                    continue;
                }
                state.probes.retain(|_, id| *id != peer_id);
                if state.libraries.remove(&peer_id) {
                    state.emit(Event::LibraryRemoved(peer_id));
                }
            }
        }
        SwarmEvent::Behaviour(BehaviourEvent::RequestResponse(req_res_event)) => {
            match req_res_event {
                request_response::Event::Message { peer, message, .. } => match message {
                    request_response::Message::Request {
                        request, channel, ..
                    } => handle_request(swarm, peer, request, channel, &state.songs),
                    request_response::Message::Response {
                        request_id,
                        response,
                    } => handle_response(swarm, peer, request_id, response, state),
                },
                request_response::Event::OutboundFailure {
                    request_id, error, ..
                } => handle_outbound_failure(request_id, &error, state),
                _ => {}
            }
        }
        _ => {}
    }
}

fn handle_outbound_failure(
    request_id: OutboundRequestId,
    error: &OutboundFailure,
    state: &mut NetworkState,
) {
    state.probes.remove(&request_id);
    if let Some(generation) = state.take_search(request_id) {
        state.emit(Event::SearchFailed {
            generation,
            error: error.to_string(),
        });
        return;
    }
    let Some(download) = state.downloads.remove(&request_id) else {
        return;
    };
    let hash = download.song.hash.clone();
    download.abort();
    state.emit(Event::DownloadFailed {
        hash,
        error: error.to_string(),
    });
}

fn handle_request(
    swarm: &mut Swarm<Behaviour>,
    peer: PeerId,
    request: music::Request,
    channel: ResponseChannel<music::Response>,
    songs: &[FileSong],
) {
    match request.body {
        Some(music::request::Body::SearchRequest(search_req)) => {
            let matching_songs = if search_req.probe == Some(true) {
                Vec::new()
            } else {
                search_songs(songs, &search_req.query)
                    .into_iter()
                    .map(FileSong::into_music_song)
                    .collect()
            };
            let search_response = music::SearchResponse {
                songs: matching_songs,
            };
            let body = music::response::Body::SearchResponse(search_response);
            let response = music::Response { body: Some(body) };

            let _ = swarm
                .behaviour_mut()
                .request_response
                .send_response(channel, response);
        }
        Some(music::request::Body::MusicRequest(music_req)) => {
            handle_music_request(swarm, peer, music_req, channel, songs);
        }
        None => println!("empty envelope"),
    }
}

fn handle_music_request(
    swarm: &mut Swarm<Behaviour>,
    peer: PeerId,
    request: music::MusicRequest,
    channel: ResponseChannel<music::Response>,
    songs: &[FileSong],
) {
    let Some(requested_song) = request.song else {
        return;
    };
    let Some(local_song) = songs.iter().find(|song| song.hash == requested_song.hash) else {
        eprintln!(
            "Song {} requested by {peer} not found locally",
            requested_song.hash
        );
        return;
    };

    match read_song_chunk(&local_song.path, request.chunk_index) {
        Ok((data, is_last)) => {
            let music_response = music::MusicResponse {
                file_name: local_song.filename.clone(),
                data,
                is_last,
            };
            let response = music::Response {
                body: Some(music::response::Body::MusicResponse(music_response)),
            };
            let _ = swarm
                .behaviour_mut()
                .request_response
                .send_response(channel, response);
        }
        Err(err) => {
            eprintln!(
                "Failed to read chunk {} of {}: {err:#}",
                request.chunk_index,
                local_song.path.display()
            );
        }
    }
}

fn handle_response(
    swarm: &mut Swarm<Behaviour>,
    peer: PeerId,
    request_id: OutboundRequestId,
    response: music::Response,
    state: &mut NetworkState,
) {
    if state.probes.remove(&request_id) == Some(peer) {
        if matches!(
            response.body,
            Some(music::response::Body::SearchResponse(_))
        ) {
            state.libraries.insert(peer);
            state.emit(Event::LibraryAvailable(peer));
        }
        return;
    }
    if let Some(generation) = state.take_search(request_id) {
        match response.body {
            Some(music::response::Body::SearchResponse(result)) => {
                state.emit(Event::SearchResults {
                    generation,
                    peer,
                    songs: result.songs,
                });
            }
            _ => state.emit(Event::SearchFailed {
                generation,
                error: "Invalid library response".into(),
            }),
        }
        return;
    }
    if let Some(music::response::Body::MusicResponse(chunk)) = response.body {
        handle_music_response(swarm, request_id, &chunk, state);
    }
}

fn handle_music_response(
    swarm: &mut Swarm<Behaviour>,
    request_id: OutboundRequestId,
    response: &music::MusicResponse,
    state: &mut NetworkState,
) {
    let Some(mut download) = state.downloads.remove(&request_id) else {
        return;
    };

    if let Err(err) = download.write_chunk(&response.data) {
        let hash = download.song.hash.clone();
        download.abort();
        state.emit(Event::DownloadFailed {
            hash,
            error: err.to_string(),
        });
        return;
    }

    if response.is_last {
        let hash = download.song.hash.clone();
        match download.finish() {
            Ok(path) => state.emit(Event::DownloadFinished { hash, path }),
            Err(err) => state.emit(Event::DownloadFailed {
                hash,
                error: err.to_string(),
            }),
        }
        return;
    }

    let Some(next_chunk) = download.chunk_index.checked_add(1) else {
        let hash = download.song.hash.clone();
        download.abort();
        state.emit(Event::DownloadFailed {
            hash,
            error: "Chunk index overflow".to_string(),
        });
        return;
    };
    download.chunk_index = next_chunk;

    let progress_event = Event::DownloadProgress {
        hash: download.song.hash.clone(),
        received_bytes: download.received_bytes,
        total_bytes: download.song.size_bytes,
    };
    let next_request_id = send_music_chunk_request(
        swarm,
        &download.peer,
        download.song.clone(),
        download.chunk_index,
    );
    state.downloads.insert(next_request_id, download);
    state.emit(progress_event);
}

fn request_catalogue(
    swarm: &mut Swarm<Behaviour>,
    peer: &PeerId,
    query: String,
    probe: Option<bool>,
) -> OutboundRequestId {
    let search = music::SearchRequest { query, probe };
    let body = music::request::Body::SearchRequest(search);
    swarm
        .behaviour_mut()
        .request_response
        .send_request(peer, music::Request { body: Some(body) })
}

fn handle_command(swarm: &mut Swarm<Behaviour>, command: Command, state: &mut NetworkState) {
    match command {
        Command::Search {
            peer,
            query,
            generation,
        } => {
            let id = request_catalogue(swarm, &peer, query, None);
            state.search = Some((id, generation));
        }
        Command::UpdateSongs(songs) => {
            state.songs = songs;
        }
        Command::Download {
            peer,
            song,
            dest_dir,
        } => {
            let song = *song;
            if state.is_downloading(&song.hash) {
                return;
            }
            let hash = song.hash.clone();
            let total_bytes = song.size_bytes;
            match ActiveDownload::start(peer, song, &dest_dir) {
                Ok(download) => {
                    let request_id = send_music_chunk_request(
                        swarm,
                        &download.peer,
                        download.song.clone(),
                        download.chunk_index,
                    );
                    state.downloads.insert(request_id, download);
                    state.emit(Event::DownloadProgress {
                        hash,
                        received_bytes: 0,
                        total_bytes,
                    });
                }
                Err(err) => {
                    state.emit(Event::DownloadFailed {
                        hash,
                        error: err.to_string(),
                    });
                }
            }
        }
    }
}

pub async fn network(
    songs: Vec<FileSong>,
    keypair: Keypair,
    mut cmd_rx: mpsc::UnboundedReceiver<Command>,
    event_tx: mpsc::UnboundedSender<Event>,
    egui_ctx: egui::Context,
) -> anyhow::Result<()> {
    let mut swarm = build_swarm(keypair)?;
    let mut state = NetworkState {
        songs,
        probes: HashMap::new(),
        libraries: HashSet::new(),
        search: None,
        downloads: HashMap::new(),
        event_tx,
        egui_ctx,
    };

    loop {
        tokio::select! {
            event = swarm.select_next_some() => {
                handle_event(&mut swarm, event, &mut state);
            }
            command = cmd_rx.recv() => {
                let Some(command) = command else {
                    break;
                };
                handle_command(&mut swarm, command, &mut state);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use tokio::time::timeout;

    #[tokio::test]
    #[ignore = "requires multicast and UDP on a local network"]
    async fn browses_only_the_selected_library() {
        let mut nodes = Vec::new();
        for title in ["first", "second", "reader"] {
            let key = Keypair::generate_ed25519();
            let peer = key.public().to_peer_id();
            let (commands, rx) = mpsc::unbounded_channel();
            let (tx, events) = mpsc::unbounded_channel();
            let track = FileSong {
                title: title.into(),
                hash: title.into(),
                artist: String::new(),
                album: String::new(),
                track: 1,
                length_secs: 1,
                size_bytes: 0,
                filename: String::new(),
                path: PathBuf::new(),
            };
            let task = tokio::spawn(network(vec![track], key, rx, tx, egui::Context::default()));
            nodes.push((peer, commands, events, task));
        }
        let (_, commands, mut events, _task) = nodes.pop().expect("reader");
        timeout(Duration::from_secs(30), async {
            let mut pending = HashSet::from([nodes[0].0, nodes[1].0]);
            while !pending.is_empty() {
                if let Event::LibraryAvailable(peer) = events.recv().await.expect("discovery") {
                    pending.remove(&peer);
                }
            }
            for (generation, peer, query, expected) in [
                (1, nodes[0].0, "", Some("first")),
                (2, nodes[1].0, "", Some("second")),
                (3, nodes[1].0, "first", None),
            ] {
                commands
                    .send(Command::Search {
                        peer,
                        query: query.into(),
                        generation,
                    })
                    .expect("search");
                loop {
                    match events.recv().await.expect("response") {
                        Event::SearchResults {
                            generation: id,
                            peer: source,
                            songs,
                        } => {
                            assert_eq!((id, source), (generation, peer));
                            assert_eq!(
                                songs
                                    .iter()
                                    .map(|song| song.title.as_str())
                                    .collect::<Vec<_>>(),
                                expected.into_iter().collect::<Vec<_>>()
                            );
                            break;
                        }
                        Event::SearchFailed { error, .. } => panic!("{error}"),
                        _ => {}
                    }
                }
            }
        })
        .await
        .expect("local discovery and browsing");
    }
}
