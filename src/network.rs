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

#[derive(NetworkBehaviour)]
struct Behaviour {
    ping: ping::Behaviour,
    mdns: MdnsBehaviour,
    request_response: cbor::Behaviour<music::Request, music::Response>,
}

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
    Search(String),
    UpdateSongs(Vec<FileSong>),
    Download {
        peer: PeerId,
        song: Box<music::Song>,
        dest_dir: PathBuf,
    },
}

pub enum Event {
    SearchResults {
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
    peers: HashSet<PeerId>,
    downloads: HashMap<OutboundRequestId, ActiveDownload>,
    event_tx: mpsc::UnboundedSender<Event>,
    egui_ctx: egui::Context,
}

impl NetworkState {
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
                state.peers.insert(peer_id);
            }
        }
        SwarmEvent::Behaviour(BehaviourEvent::Mdns(mdns::Event::Expired(list))) => {
            for (peer_id, _multiaddr) in list {
                state.peers.remove(&peer_id);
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
            let matching_songs = search_songs(songs, &search_req.query)
                .into_iter()
                .map(FileSong::into_music_song)
                .collect();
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
    match response.body {
        Some(music::response::Body::SearchResponse(search_res)) => {
            state.emit(Event::SearchResults {
                peer,
                songs: search_res.songs,
            });
        }
        Some(music::response::Body::MusicResponse(music_res)) => {
            handle_music_response(swarm, request_id, &music_res, state);
        }
        None => println!("empty envelope"),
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

fn handle_command(swarm: &mut Swarm<Behaviour>, command: Command, state: &mut NetworkState) {
    match command {
        Command::Search(query) => {
            let search_request = music::SearchRequest { query };
            let body = music::request::Body::SearchRequest(search_request);
            let request = music::Request { body: Some(body) };

            for peer_id in &state.peers {
                swarm
                    .behaviour_mut()
                    .request_response
                    .send_request(peer_id, request.clone());
            }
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
        peers: HashSet::new(),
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
    use std::{
        collections::{HashMap, HashSet},
        env, fs,
        path::{Path, PathBuf},
        sync::atomic::{AtomicU64, Ordering},
        time::{Duration, SystemTime, UNIX_EPOCH},
    };

    use eframe::egui;
    use libp2p::{
        Swarm, SwarmBuilder, futures::StreamExt as _, identity::Keypair, swarm::SwarmEvent,
    };
    use tokio::{sync::mpsc, time::timeout};

    use crate::{music, song::Song as FileSong};

    use super::{
        ActiveDownload, Behaviour, CHUNK_SIZE, Command, Event, NetworkState, handle_command,
        handle_event, read_song_chunk, sanitize_file_name, unique_dest_path,
    };

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> anyhow::Result<Self> {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |duration| duration.as_nanos());
            let unique_id = COUNTER.fetch_add(1, Ordering::Relaxed);
            let dir = env::temp_dir().join(format!("murcott_test_{label}_{stamp}_{unique_id}"));
            fs::create_dir_all(&dir)?;
            Ok(Self(dir))
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn build_loopback_swarm(keypair: Keypair) -> anyhow::Result<Swarm<Behaviour>> {
        let mut swarm = SwarmBuilder::with_existing_identity(keypair)
            .with_tokio()
            .with_quic()
            .with_behaviour(|key| {
                Behaviour::new(key.public().to_peer_id()).expect("Failed to build behaviour")
            })?
            .build();
        swarm.listen_on("/ip4/127.0.0.1/udp/0/quic-v1".parse()?)?;
        Ok(swarm)
    }

    #[test]
    fn sanitize_file_name_blocks_traversal() -> anyhow::Result<()> {
        assert_eq!(sanitize_file_name("track.wav")?, "track.wav");
        assert_eq!(sanitize_file_name("../../etc/passwd")?, "passwd");
        assert_eq!(sanitize_file_name("..\\..\\evil.mp3")?, "evil.mp3");
        assert!(sanitize_file_name("").is_err());
        assert!(sanitize_file_name(".").is_err());
        assert!(sanitize_file_name("..").is_err());
        assert!(sanitize_file_name("folder/").is_err());
        Ok(())
    }

    #[test]
    fn unique_dest_path_avoids_overwriting() -> anyhow::Result<()> {
        let temp_dir = TempDir::new("unique_path")?;
        let first = unique_dest_path(temp_dir.path(), "song.wav");
        assert_eq!(first, temp_dir.path().join("song.wav"));

        fs::write(&first, b"one")?;
        let second = unique_dest_path(temp_dir.path(), "song.wav");
        assert_eq!(second, temp_dir.path().join("song (1).wav"));

        fs::write(&second, b"two")?;
        let third = unique_dest_path(temp_dir.path(), "song.wav");
        assert_eq!(third, temp_dir.path().join("song (2).wav"));
        Ok(())
    }

    #[test]
    fn read_song_chunk_handles_boundaries() -> anyhow::Result<()> {
        let temp_dir = TempDir::new("chunks")?;

        let empty_path = temp_dir.path().join("empty.bin");
        fs::write(&empty_path, b"")?;
        let (empty_data, empty_last) = read_song_chunk(&empty_path, 0)?;
        assert_eq!(empty_data, [0_u8; 0]);
        assert!(empty_last);

        let chunk_len = usize::try_from(CHUNK_SIZE)?;
        let exact_bytes = vec![0xAB_u8; chunk_len * 2];
        let exact_path = temp_dir.path().join("exact.bin");
        fs::write(&exact_path, &exact_bytes)?;
        let (first_chunk, first_last) = read_song_chunk(&exact_path, 0)?;
        let (second_chunk, second_last) = read_song_chunk(&exact_path, 1)?;
        assert_eq!(first_chunk.len(), chunk_len);
        assert!(!first_last);
        assert_eq!(second_chunk.len(), chunk_len);
        assert!(second_last);

        let extra_bytes: Vec<u8> = (0..(chunk_len * 2 + 123))
            .map(|idx| u8::try_from(idx % 251).unwrap_or(0))
            .collect();
        let extra_path = temp_dir.path().join("extra.bin");
        fs::write(&extra_path, &extra_bytes)?;

        let mut reassembled = Vec::new();
        let mut chunk_index = 0_u32;
        loop {
            let (data, is_last) = read_song_chunk(&extra_path, chunk_index)?;
            reassembled.extend_from_slice(&data);
            if is_last {
                break;
            }
            chunk_index += 1;
        }
        assert_eq!(chunk_index, 2);
        assert_eq!(reassembled, extra_bytes);
        Ok(())
    }

    #[test]
    fn active_download_rejects_corrupted_hash_and_cleans_part() -> anyhow::Result<()> {
        let temp_dir = TempDir::new("corrupt")?;
        let expected_hash = blake3::hash(b"expected content").to_hex().to_string();
        let song = music::Song {
            hash: expected_hash,
            title: "Corrupt".to_string(),
            artist: "Tester".to_string(),
            album: String::new(),
            length_secs: 1,
            file_name: "corrupt.wav".to_string(),
            size_bytes: 16,
        };

        let mut download = ActiveDownload::start(
            Keypair::generate_ed25519().public().to_peer_id(),
            song,
            temp_dir.path(),
        )?;
        download.write_chunk(b"tampered content")?;
        assert!(download.finish().is_err());

        let remaining_entries = fs::read_dir(temp_dir.path())?.count();
        assert_eq!(remaining_entries, 0);
        Ok(())
    }

    #[tokio::test]
    async fn end_to_end_chunked_download_between_two_swarms() -> anyhow::Result<()> {
        let seeder_dir = TempDir::new("seeder")?;
        let client_dir = TempDir::new("client")?;

        let payload_len = usize::try_from(CHUNK_SIZE)? * 2 + 10_000;
        let payload: Vec<u8> = (0..payload_len)
            .map(|idx| u8::try_from(idx % 251).unwrap_or(0))
            .collect();
        let source_path = seeder_dir.path().join("demo.wav");
        fs::write(&source_path, &payload)?;
        let expected_hash = blake3::hash(&payload).to_hex().to_string();
        let size_bytes = u64::try_from(payload.len())?;

        let seeder_song = FileSong {
            hash: expected_hash.clone(),
            track: 1,
            title: "Demo".to_string(),
            artist: "Peer".to_string(),
            album: "Test".to_string(),
            length_secs: 5,
            size_bytes,
            filename: "demo.wav".to_string(),
            path: source_path,
        };
        let remote_song = seeder_song.clone().into_music_song();

        let seeder_key = Keypair::generate_ed25519();
        let seeder_peer_id = seeder_key.public().to_peer_id();
        let mut seeder_swarm = build_loopback_swarm(seeder_key)?;
        let mut client_swarm = build_loopback_swarm(Keypair::generate_ed25519())?;

        let seeder_addr = timeout(Duration::from_secs(5), async {
            loop {
                if let SwarmEvent::NewListenAddr { address, .. } =
                    seeder_swarm.select_next_some().await
                {
                    return address;
                }
            }
        })
        .await?;

        client_swarm.add_peer_address(seeder_peer_id, seeder_addr);

        let (seeder_tx, _seeder_rx) = mpsc::unbounded_channel();
        let (client_tx, mut client_rx) = mpsc::unbounded_channel();
        let mut seeder_state = NetworkState {
            songs: vec![seeder_song],
            peers: HashSet::new(),
            downloads: HashMap::new(),
            event_tx: seeder_tx,
            egui_ctx: egui::Context::default(),
        };
        let mut client_state = NetworkState {
            songs: Vec::new(),
            peers: HashSet::new(),
            downloads: HashMap::new(),
            event_tx: client_tx,
            egui_ctx: egui::Context::default(),
        };

        handle_command(
            &mut client_swarm,
            Command::Download {
                peer: seeder_peer_id,
                song: Box::new(remote_song),
                dest_dir: client_dir.path().to_path_buf(),
            },
            &mut client_state,
        );

        let mut progress_updates = 0_usize;
        let downloaded_path = timeout(Duration::from_secs(10), async {
            loop {
                while let Ok(event) = client_rx.try_recv() {
                    match event {
                        Event::DownloadProgress { .. } => progress_updates += 1,
                        Event::DownloadFinished { hash, path } => {
                            assert_eq!(hash, expected_hash);
                            return Ok::<PathBuf, anyhow::Error>(path);
                        }
                        Event::DownloadFailed { error, .. } => {
                            anyhow::bail!("Download failed unexpectedly: {error}");
                        }
                        Event::SearchResults { .. } => {}
                    }
                }

                tokio::select! {
                    event = seeder_swarm.select_next_some() => {
                        handle_event(&mut seeder_swarm, event, &mut seeder_state);
                    }
                    event = client_swarm.select_next_some() => {
                        handle_event(&mut client_swarm, event, &mut client_state);
                    }
                }
            }
        })
        .await??;

        assert!(progress_updates >= 2);
        assert_eq!(fs::read(&downloaded_path)?, payload);
        let entries: Vec<PathBuf> = fs::read_dir(client_dir.path())?
            .flatten()
            .map(|entry| entry.path())
            .collect();
        assert_eq!(entries, vec![downloaded_path]);
        Ok(())
    }
}
