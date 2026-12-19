use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::{borrow, fs, io};

use anyhow::{Context as _, ensure};

use lofty::file::{AudioFile as _, TaggedFileExt as _};
use lofty::probe::Probe;
use lofty::tag::Accessor as _;

use crate::music;

#[derive(Debug, Clone)]
pub struct Song {
    pub hash: String,
    pub track: u32,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub length_secs: u64,
    pub size_bytes: u64,
    pub filename: String,
    pub path: PathBuf,
}

impl Song {
    pub fn into_music_song(self) -> music::Song {
        music::Song {
            hash: self.hash,
            title: self.title,
            artist: self.artist,
            album: self.album,
            length_secs: self.length_secs,
            file_name: self.filename,
            size_bytes: self.size_bytes,
        }
    }
}

pub fn search_songs(songs: &[Song], query: &str) -> Vec<Song> {
    let terms: Vec<String> = query
        .to_lowercase()
        .split_whitespace()
        .map(str::to_owned)
        .collect();

    songs
        .iter()
        .filter(|song| {
            let haystack = format!("{} {} {}", song.title, song.artist, song.album).to_lowercase();
            terms.iter().all(|term| haystack.contains(term))
        })
        .cloned()
        .collect()
}

pub fn get_songs(path: &Path) -> Vec<Song> {
    let mut songs = Vec::new();
    collect_songs(path, &mut songs);
    songs
}

fn collect_songs(path: &Path, songs: &mut Vec<Song>) {
    if path.is_dir() {
        let Ok(entries) = fs::read_dir(path) else {
            return;
        };

        for entry in entries.flatten() {
            collect_songs(&entry.path(), songs);
        }
        return;
    }

    if path.is_file()
        && let Some(song) = parse_song(path)
    {
        songs.push(song);
    }
}

pub fn parse_song(path: &Path) -> Option<Song> {
    let tagged_file = Probe::open(path).ok()?.read().ok()?;
    let file = fs::File::open(path).ok()?;
    let size_bytes = file.metadata().ok()?.len();
    let hash = blake3::Hasher::new()
        .update_reader(file)
        .ok()?
        .finalize()
        .to_hex()
        .to_string();

    let filename = path
        .file_name()
        .and_then(OsStr::to_str)
        .unwrap_or_default()
        .to_string();

    let length_secs = tagged_file.properties().duration().as_secs();

    let Some(tag) = tagged_file
        .primary_tag()
        .or_else(|| tagged_file.first_tag())
    else {
        return Some(Song {
            hash,
            track: 0,
            title: filename.clone(),
            artist: String::new(),
            album: String::new(),
            length_secs,
            size_bytes,
            filename,
            path: path.to_path_buf(),
        });
    };

    Some(Song {
        hash,
        track: tag.track().unwrap_or(0),
        title: tag
            .title()
            .map_or_else(|| filename.clone(), borrow::Cow::into_owned),
        artist: tag.artist().map_or_default(borrow::Cow::into_owned),
        album: tag.album().map_or_default(borrow::Cow::into_owned),
        length_secs,
        size_bytes,
        filename,
        path: path.to_path_buf(),
    })
}

pub fn import_song(source: &Path, folder: &Path, songs: &[Song]) -> anyhow::Result<Song> {
    ensure!(source.is_file(), "Choose an audio file");
    let mut song = parse_song(source).context("Unsupported or unreadable audio")?;
    ensure!(
        !songs.iter().any(|local| local.hash == song.hash),
        "Already in the library"
    );

    if !source.starts_with(folder) {
        let destination = folder.join(source.file_name().context("Missing file name")?);
        ensure!(
            !destination.exists(),
            "A file with this name already exists"
        );
        let mut copy = tempfile::NamedTempFile::new_in(folder)?;
        io::copy(&mut fs::File::open(source)?, &mut copy)?;
        copy.persist_noclobber(&destination)?;
        song.path = destination;
    }
    Ok(song)
}
