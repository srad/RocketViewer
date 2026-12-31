use rv_domain::{PlaybackSpeed, VideoTrackInfo};

#[derive(Debug, Clone, PartialEq)]
pub struct VideoTransportState {
    pub track: VideoTrackInfo,
    pub position_ms: u64,
    pub playing: bool,
    pub muted: bool,
    pub volume_pct: u8,
    pub speed: PlaybackSpeed,
}

impl VideoTransportState {
    pub fn new(track: VideoTrackInfo, volume_pct: u8, muted: bool) -> Self {
        Self {
            track,
            position_ms: 0,
            playing: true,
            muted,
            volume_pct: volume_pct.min(100),
            speed: PlaybackSpeed::Normal,
        }
    }

    pub fn toggle_play(&mut self) {
        if !self.playing && self.position_ms >= self.track.duration_ms && self.track.duration_ms > 0
        {
            self.position_ms = 0;
        }
        self.playing = !self.playing;
    }

    pub fn toggle_mute(&mut self) {
        self.muted = !self.muted;
    }

    pub fn set_volume(&mut self, pct: u8) {
        self.volume_pct = pct.min(100);
        if self.volume_pct > 0 {
            self.muted = false;
        }
    }

    pub fn seek_ms(&mut self, ms: u64) {
        self.position_ms = ms.min(self.track.duration_ms);
    }

    pub fn frame_duration_ms(&self) -> u64 {
        let fps = if self.track.fps.is_finite() && self.track.fps > 0.0 {
            self.track.fps
        } else {
            30.0
        };
        (1000.0 / fps).round().max(1.0) as u64
    }

    pub fn step_forward(&mut self) {
        self.playing = false;
        self.position_ms = self
            .position_ms
            .saturating_add(self.frame_duration_ms())
            .min(self.track.duration_ms);
    }

    pub fn step_backward(&mut self) {
        self.playing = false;
        self.position_ms = self.position_ms.saturating_sub(self.frame_duration_ms());
    }

    pub fn tick(&mut self, elapsed_ms: u32) -> bool {
        if !self.playing {
            return false;
        }
        let delta = (elapsed_ms as f32 * self.speed.multiplier()).round() as u64;
        if delta == 0 {
            return false;
        }
        let next = self.position_ms.saturating_add(delta);
        if next >= self.track.duration_ms {
            self.position_ms = self.track.duration_ms;
            self.playing = false;
        } else {
            self.position_ms = next;
        }
        true
    }
}
