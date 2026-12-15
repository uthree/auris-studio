//! The voice map's doors on the session: capturing a scan, keeping what it measured, and
//! auditioning a speaker without a track.

use std::sync::Arc;

use super::Session;
use crate::SessionError;
use crate::voice_ranges::{
    RangeScanReport, RangeScanVoice, VoiceRangeScanJob, VoiceRangeScanResult,
};
use crate::voice_timbres::{
    PREVIEW_PITCH, VoiceMap, VoiceMapJob, VoiceMapResult, VoiceMapSource, VoicePreview,
    VoicePreviewJob, VoiceTimbreBook,
};

impl Session {
    /// Every voice timbre this installation has measured.
    pub fn voice_timbres(&self) -> &VoiceTimbreBook {
        &self.voice_timbres.book
    }

    /// Keeps measured voice timbres, replacing earlier measurements of the same voices and
    /// speakers.
    pub fn keep_voice_timbres(
        &mut self,
        entries: Vec<crate::voice_timbres::VoiceTimbreEntry>,
    ) -> Result<(), SessionError> {
        self.voice_timbres.keep(entries)
    }

    /// Captures a scan of every installed voice — the standard voice folders and those in
    /// `settings` — to measure on a worker. `refresh` sings every speaker again rather than
    /// reading the book.
    ///
    /// The voices are opened as a person opening a picker opens them: a voice entry pointing
    /// at a network path is opened too. An agent's search takes
    /// [`Self::voice_map_job_for_automatic_access`] instead.
    pub fn voice_map_job(&mut self, settings: &crate::Settings, refresh: bool) -> VoiceMapJob {
        self.voice_map_job_with(settings, refresh, false)
    }

    /// [`Self::voice_map_job`] under the automatic access policy an agent's tools follow.
    pub fn voice_map_job_for_automatic_access(
        &mut self,
        settings: &crate::Settings,
        refresh: bool,
    ) -> VoiceMapJob {
        self.voice_map_job_with(settings, refresh, true)
    }

    fn voice_map_job_with(
        &mut self,
        settings: &crate::Settings,
        refresh: bool,
        automatic: bool,
    ) -> VoiceMapJob {
        self.voice_map_for_entries(
            crate::library::voices_with_settings(settings),
            refresh,
            automatic,
        )
    }

    pub(crate) fn voice_map_for_entries(
        &mut self,
        entries: Vec<(String, std::path::PathBuf)>,
        refresh: bool,
        automatic: bool,
    ) -> VoiceMapJob {
        let voices = entries
            .into_iter()
            .map(|(name, path)| VoiceMapSource {
                load: if automatic {
                    self.begin_local_singer_voice_load(&path)
                } else {
                    self.begin_singer_voice_load(&path)
                },
                name,
                path,
            })
            .collect();
        VoiceMapJob {
            voices,
            book: self.voice_timbres.book.clone(),
            refresh,
        }
    }

    /// Keeps what a finished scan measured in the installation's book and hands the voices it
    /// opened to the session's cache, so choosing one of them next does not open it again.
    /// Returns the map. A book that cannot be written is logged: the map is still good for
    /// this run, and the next scan sings those speakers again.
    pub fn finish_voice_map(&mut self, result: VoiceMapResult) -> VoiceMap {
        for loaded in result.loaded {
            let _ = self.continue_singer_voice_load(loaded);
        }
        if let Err(error) = self.voice_timbres.keep(result.measured) {
            log::warn!("could not keep measured voice timbres: {error}");
        }
        result.map
    }

    /// Captures an audition of a mapped speaker at `pitch`, to sing on a worker; hand the
    /// result to [`Self::voice_preview_buffer`]. The map's own middle-C recording, where it has
    /// one, needs no job: see [`Self::voice_map_preview`].
    pub fn voice_preview_job(
        &mut self,
        map: &VoiceMap,
        index: usize,
        pitch: u8,
    ) -> Result<VoicePreviewJob, SessionError> {
        let point = map
            .points()
            .get(index)
            .ok_or_else(|| SessionError::MusicAnalysis("unknown mapped voice".into()))?;
        if pitch > 127 {
            return Err(SessionError::MusicAnalysis(
                "preview pitch must be a MIDI note from 0 to 127".into(),
            ));
        }
        Ok(VoicePreviewJob {
            load: self.begin_singer_voice_load(&point.entry.voice),
            speaker: point.entry.speaker.clone(),
            pitch,
        })
    }

    /// The buffer the output plays for a sung audition: resampled to the device's rate and
    /// matched to the instrument map's audition level, so a voice and an instrument heard one
    /// after the other are heard at one level. Keeps the voice the worker opened.
    pub fn voice_preview_buffer(&mut self, preview: VoicePreview) -> Arc<auris_core::AudioBuffer> {
        let _ = self.continue_singer_voice_load(preview.loaded);
        self.matched_voice_buffer(&preview.samples, preview.sample_rate)
    }

    /// The map's own middle-C audition of a speaker, where this scan sang it.
    pub fn voice_map_preview(
        &self,
        map: &VoiceMap,
        index: usize,
        pitch: u8,
    ) -> Option<Arc<auris_core::AudioBuffer>> {
        let point = map.points().get(index)?;
        let samples = point.preview.as_ref().filter(|_| pitch == PREVIEW_PITCH)?;
        Some(self.matched_voice_buffer(samples, point.preview_rate))
    }

    /// Captures a range scan of every speaker on `map` whose range has not been measured, to
    /// run on a worker. Each speaker costs a few minutes of synthesised audio, so this is only
    /// ever started on request.
    pub fn voice_range_scan_job(&mut self, map: &VoiceMap) -> VoiceRangeScanJob {
        let mut voices: Vec<(std::path::PathBuf, String, Vec<String>)> = Vec::new();
        for point in map.points() {
            let entry = &point.entry;
            if self
                .voice_range(&entry.voice, Some(&entry.speaker))
                .is_some()
            {
                continue;
            }
            match voices.iter_mut().find(|(path, _, _)| *path == entry.voice) {
                Some((_, _, speakers)) => speakers.push(entry.speaker.clone()),
                None => voices.push((
                    entry.voice.clone(),
                    entry.voice_name.clone(),
                    vec![entry.speaker.clone()],
                )),
            }
        }
        let voices = voices
            .into_iter()
            .map(|(path, name, speakers)| RangeScanVoice {
                load: self.begin_singer_voice_load(&path),
                name,
                speakers,
            })
            .collect();
        VoiceRangeScanJob { voices }
    }

    /// Keeps what a finished range scan measured, and the voices it opened.
    pub fn finish_voice_range_scan(&mut self, result: VoiceRangeScanResult) -> RangeScanReport {
        for loaded in result.loaded {
            let _ = self.continue_singer_voice_load(loaded);
        }
        let measured = result.entries.len();
        let unsaved = self
            .keep_voice_ranges(result.entries)
            .err()
            .map(|error| error.to_string());
        RangeScanReport {
            measured,
            failures: result.failures,
            cancelled: result.cancelled,
            unsaved,
        }
    }

    fn matched_voice_buffer(&self, samples: &[f32], rate: u32) -> Arc<auris_core::AudioBuffer> {
        let buffer = self.singer_preview_buffer(samples, f64::from(rate));
        let mut buffer = Arc::unwrap_or_clone(buffer);
        buffer.sanitize();
        if buffer.peak() > 1e-8 {
            super::timbre::level_match(&mut buffer);
        }
        Arc::new(buffer)
    }
}
