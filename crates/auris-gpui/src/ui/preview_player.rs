//! Playback state and readouts shared by desktop and touch preview controls.
use auris_session::OutputPreviewStatus;

pub(crate) struct PlayerDisplay {
    pub(crate) duration: f64,
    pub(crate) position: f64,
    pub(crate) elapsed: String,
    pub(crate) total: String,
    pub(crate) volume: f32,
    pub(crate) muted: bool,
}

impl PlayerDisplay {
    pub(crate) fn fraction(&self) -> f32 {
        if self.duration > 0.0 {
            (self.position / self.duration) as f32
        } else {
            0.0
        }
    }
}

pub(crate) struct PlayerState {
    status: Option<OutputPreviewStatus>,
    position: f64,
    volume: f32,
    muted: bool,
}

impl Default for PlayerState {
    fn default() -> Self {
        Self {
            status: None,
            position: 0.0,
            volume: 1.0,
            muted: false,
        }
    }
}

impl Drop for PlayerState {
    fn drop(&mut self) {
        self.stop();
    }
}

impl PlayerState {
    pub(crate) fn reset_audio(&mut self) {
        self.stop();
        self.position = 0.0;
    }

    pub(crate) fn stop(&mut self) {
        self.position = self.position();
        if let Some(status) = self.status.take() {
            status.stop();
        }
    }

    pub(crate) fn start(&mut self, status: OutputPreviewStatus) {
        self.stop();
        self.status = Some(status);
    }

    pub(crate) fn options(&self, duration: f64) -> auris_session::OutputPreviewOptions {
        let position = self.position();
        auris_session::OutputPreviewOptions {
            position_seconds: if position >= duration { 0.0 } else { position },
            volume: if self.muted { 0.0 } else { self.volume },
            loop_start_seconds: None,
        }
    }

    pub(crate) fn toggle_pause(&self) -> bool {
        if let Some(status) = &self.status
            && status.is_active()
            && status.position_seconds() < status.duration_seconds()
        {
            status.set_paused(status.is_playing());
            true
        } else {
            false
        }
    }

    fn position(&self) -> f64 {
        self.status
            .as_ref()
            .map_or(self.position, OutputPreviewStatus::position_seconds)
    }

    /// Whether the current audition reports active playback.
    pub(crate) fn playing(&self) -> bool {
        self.status
            .as_ref()
            .is_some_and(OutputPreviewStatus::is_playing)
    }

    pub(crate) fn seek(&mut self, seconds: f64) {
        self.position = seconds;
        if let Some(status) = &self.status {
            status.seek_seconds(seconds);
        }
    }

    pub(crate) fn set_volume(&mut self, volume: f32) {
        self.volume = volume;
        self.muted = false;
        self.apply_volume();
    }

    pub(crate) fn toggle_mute(&mut self) {
        self.muted = !self.muted;
        self.apply_volume();
    }

    pub(crate) fn active(&self) -> bool {
        self.status
            .as_ref()
            .is_some_and(OutputPreviewStatus::is_active)
    }

    pub(crate) fn display(&self, fallback: f64, timeline: Option<f64>) -> PlayerDisplay {
        let duration = timeline.unwrap_or_else(|| {
            if self.active() {
                self.status
                    .as_ref()
                    .map_or(fallback, OutputPreviewStatus::duration_seconds)
            } else {
                fallback
            }
        });
        let position = self.position().min(duration);
        PlayerDisplay {
            duration,
            position,
            elapsed: time_label(position),
            total: time_label(duration),
            volume: self.volume,
            muted: self.muted || self.volume == 0.0,
        }
    }

    fn apply_volume(&self) {
        if let Some(status) = &self.status {
            status.set_volume(if self.muted { 0.0 } else { self.volume });
        }
    }
}

pub(crate) fn time_label(seconds: f64) -> String {
    let seconds = seconds.max(0.0).floor() as u64;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_player_preserves_per_song_seek_and_gain_until_reset() {
        let mut player = PlayerState::default();
        player.seek(65.5);
        player.set_volume(0.375);
        player.toggle_mute();
        assert_eq!(player.options(131.).volume, 0.);
        assert_eq!(player.options(131.).position_seconds, 65.5);
        let display = player.display(131., None);
        assert_eq!(
            (display.elapsed.as_str(), display.total.as_str()),
            ("1:05", "2:11")
        );
        assert_eq!(display.fraction(), 0.5);
        assert!(display.muted);
        player.toggle_mute();
        assert_eq!(player.options(131.).volume, 0.375);
        assert_eq!(player.options(60.).position_seconds, 0.);
        assert_eq!(player.display(131., Some(60.)).fraction(), 1.);
        player.reset_audio();
        assert_eq!(player.display(0., None).fraction(), 0.);
        assert_eq!(player.options(131.).position_seconds, 0.);
        assert_eq!(player.options(131.).volume, 0.375);
    }
}
