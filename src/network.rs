use std::{
    collections::{HashMap, HashSet},
    ffi::OsStr,
    fs,
    io::{self, Read as _, Seek as _, SeekFrom, Write as _},
    path::{Path, PathBuf},
};

use async_trait::async_trait;
use chrono::Local;
use eframe::egui;
use libp2p::{
    Multiaddr, PeerId, StreamProtocol, Swarm, SwarmBuilder,
    core::ConnectedPoint,
    futures::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _, StreamExt as _},
    identify,
    identity::{Keypair, PublicKey},
    mdns::{self, tokio::Behaviour as MdnsBehaviour},
    multiaddr::Protocol,
    ping,
    request_response::{
        self, OutboundFailure, OutboundRequestId, ProtocolSupport, ResponseChannel,
    },
    swarm::{ConnectionError, NetworkBehaviour, SwarmEvent},
};
use prost::Message as _;
use tokio::sync::mpsc;

use crate::{
    music,
    song::{Song as FileSong, search_songs},
};

const PROTOCOL: StreamProtocol = StreamProtocol::new("/bitruisseau/1.0.0");
const PEER_NAME: &str = "theo";
const CHUNK_SIZE: u64 = 256 * 1024;
const REQUEST_SIZE_MAXIMUM: u64 = 1024 * 1024;
const RESPONSE_SIZE_MAXIMUM: u64 = 10 * 1024 * 1024;

#[derive(Default, Clone)]
struct ProtobufCodec;

async fn read_raw_message<Stream>(stream: &mut Stream, max_size: u64) -> io::Result<Vec<u8>>
where
    Stream: AsyncRead + Unpin + Send,
{
    let mut buf = Vec::new();
    stream
        .take(max_size.saturating_add(1))
        .read_to_end(&mut buf)
        .await?;

    if u64::try_from(buf.len()).unwrap_or(u64::MAX) > max_size {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("Protobuf message exceeds maximum size of {max_size} bytes"),
        ));
    }

    Ok(buf)
}

fn format_wire_preview(buf: &[u8]) -> String {
    if buf.is_empty() {
        return "0 octet (stream fermé sans données)".to_string();
    }
    let slice = &buf[..buf.len().min(64)];
    let hex = slice
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .join(" ");
    let ascii: String = slice
        .iter()
        .map(|byte| {
            if byte.is_ascii_graphic() || *byte == b' ' {
                char::from(*byte)
            } else {
                '.'
            }
        })
        .collect();
    let suffix = if buf.len() > slice.len() { " ..." } else { "" };
    format!("{} octet(s) | hex: {hex}{suffix} | ascii: \"{ascii}{suffix}\"", buf.len())
}

#[async_trait]
impl request_response::Codec for ProtobufCodec {
    type Protocol = StreamProtocol;
    type Request = music::Request;
    type Response = music::Response;

    async fn read_request<Stream>(
        &mut self,
        _protocol: &Self::Protocol,
        stream: &mut Stream,
    ) -> io::Result<Self::Request>
    where
        Stream: AsyncRead + Unpin + Send,
    {
        let buf = read_raw_message(stream, REQUEST_SIZE_MAXIMUM).await?;
        let req = music::Request::decode(buf.as_slice()).map_err(|err| {
            log_warn(
                "WIRE",
                &format!("Requête invalide ({err}) — {}", format_wire_preview(&buf)),
            );
            io::Error::new(io::ErrorKind::InvalidData, err)
        })?;
        if req.body.is_none() {
            log_warn("WIRE", &format!("Requête sans body — {}", format_wire_preview(&buf)));
        }
        Ok(req)
    }

    async fn read_response<Stream>(
        &mut self,
        _protocol: &Self::Protocol,
        stream: &mut Stream,
    ) -> io::Result<Self::Response>
    where
        Stream: AsyncRead + Unpin + Send,
    {
        let buf = read_raw_message(stream, RESPONSE_SIZE_MAXIMUM).await?;
        let res = music::Response::decode(buf.as_slice()).map_err(|err| {
            log_warn(
                "WIRE",
                &format!("Réponse invalide ({err}) — {}", format_wire_preview(&buf)),
            );
            io::Error::new(io::ErrorKind::InvalidData, err)
        })?;
        if res.body.is_none() {
            log_warn("WIRE", &format!("Réponse sans body — {}", format_wire_preview(&buf)));
        }
        Ok(res)
    }

    async fn write_request<Stream>(
        &mut self,
        _protocol: &Self::Protocol,
        stream: &mut Stream,
        req: Self::Request,
    ) -> io::Result<()>
    where
        Stream: AsyncWrite + Unpin + Send,
    {
        let buf = req.encode_to_vec();
        stream.write_all(&buf).await?;
        Ok(())
    }

    async fn write_response<Stream>(
        &mut self,
        _protocol: &Self::Protocol,
        stream: &mut Stream,
        res: Self::Response,
    ) -> io::Result<()>
    where
        Stream: AsyncWrite + Unpin + Send,
    {
        let buf = res.encode_to_vec();
        stream.write_all(&buf).await?;
        Ok(())
    }
}

#[derive(NetworkBehaviour)]
struct Behaviour {
    ping: ping::Behaviour,
    identify: identify::Behaviour,
    mdns: MdnsBehaviour,
    request_response: request_response::Behaviour<ProtobufCodec>,
}

impl Behaviour {
    fn new(local_public_key: PublicKey) -> anyhow::Result<Self> {
        let peer_id = local_public_key.to_peer_id();
        let identify_config = identify::Config::new(PROTOCOL.as_ref().to_string(), local_public_key)
            .with_agent_version(format!("murcott/{PEER_NAME}"));
        Ok(Self {
            ping: ping::Behaviour::default(),
            identify: identify::Behaviour::new(identify_config),
            mdns: MdnsBehaviour::new(mdns::Config::default(), peer_id)?,
            request_response: request_response::Behaviour::new(
                [(PROTOCOL, ProtocolSupport::Full)],
                request_response::Config::default(),
            ),
        })
    }
}

pub enum Command {
    Search(String),
    SearchPeer {
        peer: PeerId,
        query: String,
    },
    UpdateSongs(Vec<FileSong>),
    Download {
        peer: PeerId,
        song: Box<music::Song>,
        dest_dir: PathBuf,
    },
}

pub enum Event {
    PeerDiscovered {
        peer: PeerId,
    },
    PeerConnected {
        peer: PeerId,
    },
    SearchResults {
        peer: PeerId,
        peer_name: String,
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
    mdns_peers: HashSet<PeerId>,
    connected_peers: HashSet<PeerId>,
    peer_names: HashMap<PeerId, String>,
    downloads: HashMap<OutboundRequestId, ActiveDownload>,
    event_tx: mpsc::UnboundedSender<Event>,
    egui_ctx: egui::Context,
}

impl NetworkState {
    fn known_peers(&self) -> HashSet<PeerId> {
        self.mdns_peers
            .union(&self.connected_peers)
            .copied()
            .collect()
    }

    fn peer_label(&self, peer: &PeerId) -> String {
        let short = short_peer(peer);
        self.peer_names
            .get(peer)
            .filter(|name| !name.is_empty())
            .map_or_else(|| short.clone(), |name| format!("{name} ({short})"))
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

const ANSI_RESET: &str = "\x1b[0m";
const ANSI_DIM: &str = "\x1b[90m";
const ANSI_CYAN: &str = "\x1b[36m";
const ANSI_GREEN: &str = "\x1b[32m";
const ANSI_YELLOW: &str = "\x1b[33m";
const ANSI_RED: &str = "\x1b[31m";
const ANSI_MAGENTA: &str = "\x1b[35m";

fn log_info(tag: &str, color: &str, message: &str) {
    let time = Local::now().format("%H:%M:%S");
    println!("{ANSI_DIM}{time}{ANSI_RESET} {color}[{tag:<4}]{ANSI_RESET} {message}");
}

fn log_warn(tag: &str, message: &str) {
    let time = Local::now().format("%H:%M:%S");
    eprintln!("{ANSI_DIM}{time}{ANSI_RESET} {ANSI_YELLOW}[{tag:<4}]{ANSI_RESET} {message}");
}

fn log_err(tag: &str, message: &str) {
    let time = Local::now().format("%H:%M:%S");
    eprintln!("{ANSI_DIM}{time}{ANSI_RESET} {ANSI_RED}[{tag:<4}]{ANSI_RESET} {message}");
}

fn short_peer(peer: &PeerId) -> String {
    let full = peer.to_string();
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

fn format_multiaddr(addr: &Multiaddr) -> String {
    let mut host = None;
    let mut port = None;
    for proto in addr {
        match proto {
            Protocol::Ip4(ip) => host = Some(ip.to_string()),
            Protocol::Ip6(ip) => host = Some(format!("[{ip}]")),
            Protocol::Udp(num) | Protocol::Tcp(num) => port = Some(num),
            _ => {}
        }
    }
    match (host, port) {
        (Some(ip), Some(num)) => format!("{ip}:{num}"),
        (Some(ip), None) => ip,
        _ => addr.to_string(),
    }
}

fn format_endpoint(endpoint: &ConnectedPoint) -> (&'static str, String) {
    match endpoint {
        ConnectedPoint::Dialer { address, .. } => ("->", format_multiaddr(address)),
        ConnectedPoint::Listener { send_back_addr, .. } => ("<-", format_multiaddr(send_back_addr)),
    }
}

fn format_close_cause(cause: Option<&ConnectionError>) -> &'static str {
    let Some(err) = cause else {
        return "normale";
    };
    let text = err.to_string();
    if text.contains("ApplicationClosed") {
        "fermée par le pair"
    } else if text.contains("TimedOut") || text.contains("timed out") {
        "timeout"
    } else if text.contains("Reset") {
        "réinitialisée"
    } else {
        "déconnexion"
    }
}

fn format_outbound_failure(error: &OutboundFailure) -> String {
    match error {
        OutboundFailure::UnsupportedProtocols => format!("protocole {PROTOCOL} non supporté"),
        OutboundFailure::DialFailure => "impossible de joindre le pair".to_string(),
        OutboundFailure::Timeout => "délai dépassé (timeout)".to_string(),
        OutboundFailure::ConnectionClosed => "connexion fermée".to_string(),
        OutboundFailure::Io(io_err) => format!("erreur réseau ({io_err})"),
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
        .with_behaviour(|key| Behaviour::new(key.public()).expect("Failed to build behaviour"))?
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
        SwarmEvent::NewListenAddr { address, .. } => {
            log_info(
                "NET",
                ANSI_CYAN,
                &format!("Écoute sur {}", format_multiaddr(&address)),
            );
        }
        SwarmEvent::Behaviour(BehaviourEvent::Mdns(mdns::Event::Discovered(list))) => {
            for (peer_id, multiaddr) in list {
                let is_new = state.mdns_peers.insert(peer_id);
                if is_new {
                    log_info(
                        "MDNS",
                        ANSI_CYAN,
                        &format!(
                            "+ {} @ {} ({} pair(s))",
                            state.peer_label(&peer_id),
                            format_multiaddr(&multiaddr),
                            state.known_peers().len()
                        ),
                    );
                }
                state.emit(Event::PeerDiscovered { peer: peer_id });
            }
        }
        SwarmEvent::Behaviour(BehaviourEvent::Mdns(mdns::Event::Expired(list))) => {
            for (peer_id, multiaddr) in list {
                if state.mdns_peers.remove(&peer_id) {
                    log_info(
                        "MDNS",
                        ANSI_DIM,
                        &format!(
                            "- {} @ {} ({} pair(s))",
                            state.peer_label(&peer_id),
                            format_multiaddr(&multiaddr),
                            state.known_peers().len()
                        ),
                    );
                }
            }
        }
        SwarmEvent::ConnectionEstablished {
            peer_id, endpoint, ..
        } => {
            state.connected_peers.insert(peer_id);
            let (arrow, addr) = format_endpoint(&endpoint);
            log_info(
                "CONN",
                ANSI_GREEN,
                &format!("Connecté {arrow} {} ({addr})", state.peer_label(&peer_id)),
            );
            state.emit(Event::PeerConnected { peer: peer_id });
        }
        SwarmEvent::ConnectionClosed {
            peer_id,
            num_established,
            cause,
            ..
        } => {
            if num_established == 0 {
                state.connected_peers.remove(&peer_id);
            }
            let reason = format_close_cause(cause.as_ref());
            log_info(
                "CONN",
                ANSI_DIM,
                &format!("Déconnecté  {} ({reason})", state.peer_label(&peer_id)),
            );
        }
        SwarmEvent::OutgoingConnectionError { peer_id, error, .. } => {
            let target = peer_id.map_or_else(|| "inconnu".to_string(), |id| state.peer_label(&id));
            let short_err = if error.to_string().contains("timed out") {
                "handshake timeout".to_string()
            } else {
                error.to_string()
            };
            log_warn("CONN", &format!("Échec connexion -> {target} : {short_err}"));
        }
        SwarmEvent::IncomingConnectionError { error, .. } => {
            log_warn("CONN", &format!("Échec connexion entrante : {error}"));
        }
        SwarmEvent::Behaviour(BehaviourEvent::Identify(identify_event)) => {
            handle_identify_event(identify_event, state);
        }
        SwarmEvent::Behaviour(BehaviourEvent::RequestResponse(req_res_event)) => {
            handle_request_response_event(swarm, req_res_event, state);
        }
        _ => {}
    }
}

fn handle_identify_event(identify_event: identify::Event, state: &NetworkState) {
    match identify_event {
        identify::Event::Received { peer_id, info, .. } => {
            let protocols = info
                .protocols
                .iter()
                .map(AsRef::as_ref)
                .collect::<Vec<_>>()
                .join(", ");
            log_info(
                "ID",
                ANSI_MAGENTA,
                &format!(
                    "{} | agent: {} | proto: {} | supporte: [{protocols}]",
                    state.peer_label(&peer_id),
                    info.agent_version,
                    info.protocol_version
                ),
            );
        }
        identify::Event::Error { peer_id, error, .. } => {
            log_warn(
                "ID",
                &format!("{} : identify échoué ({error})", state.peer_label(&peer_id)),
            );
        }
        identify::Event::Sent { .. } | identify::Event::Pushed { .. } => {}
    }
}

fn handle_request_response_event(
    swarm: &mut Swarm<Behaviour>,
    req_res_event: request_response::Event<music::Request, music::Response>,
    state: &mut NetworkState,
) {
    match req_res_event {
        request_response::Event::Message { peer, message, .. } => match message {
            request_response::Message::Request {
                request, channel, ..
            } => handle_request(swarm, peer, request, channel, state),
            request_response::Message::Response {
                request_id,
                response,
            } => handle_response(swarm, peer, request_id, response, state),
        },
        request_response::Event::OutboundFailure {
            peer,
            request_id,
            error,
            ..
        } => {
            log_warn(
                "SYNC",
                &format!(
                    "{} : {}",
                    state.peer_label(&peer),
                    format_outbound_failure(&error)
                ),
            );
            handle_outbound_failure(request_id, &error, state);
        }
        request_response::Event::InboundFailure { peer, error, .. } => {
            log_warn(
                "SYNC",
                &format!("Requête invalide de {} : {error}", state.peer_label(&peer)),
            );
        }
        request_response::Event::ResponseSent { .. } => {}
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
    state: &NetworkState,
) {
    match request.body {
        Some(music::request::Body::SearchRequest(search_req)) => {
            let matching_songs = search_songs(&state.songs, &search_req.query)
                .into_iter()
                .map(FileSong::into_music_song)
                .collect::<Vec<_>>();
            log_info(
                "SYNC",
                ANSI_YELLOW,
                &format!(
                    "Recherche <- {} (query={:?}) -> {} morceau(x)",
                    state.peer_label(&peer),
                    search_req.query,
                    matching_songs.len()
                ),
            );
            let search_response = music::SearchResponse {
                name: PEER_NAME.to_string(),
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
            handle_music_request(swarm, peer, music_req, channel, state);
        }
        None => log_warn(
            "SYNC",
            &format!("Requête vide reçue de {}", state.peer_label(&peer)),
        ),
    }
}

fn handle_music_request(
    swarm: &mut Swarm<Behaviour>,
    peer: PeerId,
    request: music::MusicRequest,
    channel: ResponseChannel<music::Response>,
    state: &NetworkState,
) {
    let Some(requested_song) = request.song else {
        return;
    };
    let Some(local_song) = state
        .songs
        .iter()
        .find(|song| song.hash == requested_song.hash)
    else {
        log_warn(
            "DL",
            &format!(
                "Morceau introuvable demandé par {} ({})",
                state.peer_label(&peer),
                requested_song.title
            ),
        );
        return;
    };

    if request.chunk_index == 0 {
        log_info(
            "DL",
            ANSI_MAGENTA,
            &format!(
                "Envoi -> {} : \"{}\"",
                state.peer_label(&peer),
                local_song.title
            ),
        );
    }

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
            log_err(
                "DL",
                &format!(
                    "Lecture chunk {} impossible ({}) : {err:#}",
                    request.chunk_index,
                    local_song.path.display()
                ),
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
            if !search_res.name.is_empty() {
                state.peer_names.insert(peer, search_res.name.clone());
            }
            log_info(
                "SYNC",
                ANSI_YELLOW,
                &format!(
                    "Réponse  <- {} : {} morceau(x)",
                    state.peer_label(&peer),
                    search_res.songs.len()
                ),
            );
            state.emit(Event::SearchResults {
                peer,
                peer_name: search_res.name,
                songs: search_res.songs,
            });
        }
        Some(music::response::Body::MusicResponse(music_res)) => {
            handle_music_response(swarm, request_id, &music_res, state);
        }
        None => log_warn(
            "SYNC",
            &format!("Réponse vide reçue de {}", state.peer_label(&peer)),
        ),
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
        let title = download.song.title.clone();
        let peer_label = state.peer_label(&download.peer);
        match download.finish() {
            Ok(path) => {
                log_info(
                    "DL",
                    ANSI_GREEN,
                    &format!("Terminé  <- {peer_label} : \"{title}\" -> {}", path.display()),
                );
                state.emit(Event::DownloadFinished { hash, path });
            }
            Err(err) => {
                log_err(
                    "DL",
                    &format!("Échec    <- {peer_label} : \"{title}\" ({err})"),
                );
                state.emit(Event::DownloadFailed {
                    hash,
                    error: err.to_string(),
                });
            }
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

            for peer_id in state.known_peers() {
                swarm
                    .behaviour_mut()
                    .request_response
                    .send_request(&peer_id, request.clone());
            }
        }
        Command::SearchPeer { peer, query } => {
            let search_request = music::SearchRequest { query };
            let body = music::request::Body::SearchRequest(search_request);
            let request = music::Request { body: Some(body) };
            swarm
                .behaviour_mut()
                .request_response
                .send_request(&peer, request);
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
    let local_id = *swarm.local_peer_id();
    log_info(
        "NET",
        ANSI_CYAN,
        &format!(
            "Démarré — {PEER_NAME} ({}) | proto {PROTOCOL}",
            short_peer(&local_id)
        ),
    );
    let mut state = NetworkState {
        songs,
        mdns_peers: HashSet::new(),
        connected_peers: HashSet::new(),
        peer_names: HashMap::new(),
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
    use libp2p::{futures::io::Cursor, request_response::Codec as _};

    use super::*;

    #[tokio::test]
    async fn protobuf_codec_roundtrip_request() -> io::Result<()> {
        let mut codec = ProtobufCodec;
        let expected = music::Request {
            body: Some(music::request::Body::SearchRequest(music::SearchRequest {
                query: "daft punk".to_string(),
            })),
        };

        let mut wire = Vec::new();
        codec
            .write_request(&PROTOCOL, &mut wire, expected.clone())
            .await?;

        let mut reader = Cursor::new(wire);
        let decoded = codec.read_request(&PROTOCOL, &mut reader).await?;
        assert_eq!(decoded, expected);
        Ok(())
    }

    #[tokio::test]
    async fn protobuf_codec_roundtrip_response() -> io::Result<()> {
        let mut codec = ProtobufCodec;
        let expected = music::Response {
            body: Some(music::response::Body::MusicResponse(music::MusicResponse {
                file_name: "track.wav".to_string(),
                data: vec![0x00, 0x01, 0x18, 0xff],
                is_last: true,
            })),
        };

        let mut wire = Vec::new();
        codec
            .write_response(&PROTOCOL, &mut wire, expected.clone())
            .await?;

        let mut reader = Cursor::new(wire);
        let decoded = codec.read_response(&PROTOCOL, &mut reader).await?;
        assert_eq!(decoded, expected);
        Ok(())
    }

    #[tokio::test]
    async fn protobuf_codec_rejects_oversized_message() {
        let oversized = vec![0_u8; 32];
        let mut reader = Cursor::new(oversized);
        let result = read_raw_message(&mut reader, 16).await;
        assert!(result.is_err());
    }
}
