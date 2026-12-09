use std::{fs::File, path::Path};

use anyhow::Result;
use chrono::Duration;
use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Player};

pub struct AudioPlayer {
    _device_sink: MixerDeviceSink,
    player: Player,
}

impl AudioPlayer {
    pub fn new() -> Result<Self> {
        let device = DeviceSinkBuilder::open_default_sink()?;
        let player = Player::connect_new(device.mixer());
        Ok(Self {
            _device_sink: device,
            player,
        })
    }

    pub fn play_file(&self, path: &Path) -> Result<()> {
        let file = File::open(path)?;
        let source = Decoder::try_from(file)?;
        self.player.clear();
        self.player.append(source);
        self.player.play();
        Ok(())
    }

    pub fn pause(&self) {
        if self.player.is_paused() {
            self.player.play();
        } else {
            self.player.pause();
        }
    }

    pub fn is_pause(&self) -> bool {
        self.player.is_paused()
    }

    pub fn is_finished(&self) -> bool {
        self.player.empty()
    }

    pub fn set_volume(&self, volume: f32) {
        self.player.set_volume(volume);
    }

    pub fn position(&self) -> Duration {
        Duration::from_std(self.player.get_pos()).expect("Failed to get duration")
    }

    pub fn seek(&self, target: Duration) {
        let _ = self
            .player
            .try_seek(target.to_std().expect("Failed to convert duration"));
    }
}
