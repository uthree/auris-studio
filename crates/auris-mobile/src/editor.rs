use std::{
    error::Error,
    path::{Path, PathBuf},
};

use auris_session::prelude::{
    ClipId, Note, OfflineOptions, Session, SessionOptions, TICKS_PER_QUARTER, Ticks, TrackKind,
};

pub(super) type Result<T> = std::result::Result<T, Box<dyn Error>>;

const STEP_TICKS: i64 = TICKS_PER_QUARTER / 4;
const STEPS: i64 = 16;
const BAR: Ticks = Ticks(STEPS * STEP_TICKS);

pub(super) struct Editor {
    session: Session,
    clip: ClipId,
    document: PathBuf,
}

impl Editor {
    pub(super) fn open(root: &Path, options: SessionOptions) -> Result<Self> {
        let mut session = Session::new(options)?;
        let document = root.join("Sketch/Sketch.auris");
        if !document.try_exists()? {
            std::fs::create_dir_all(root)?;
            let track = session.add_default_instrument_track("Piano")?;
            session.add_midi_clip(track, "Piano", Ticks::ZERO, BAR)?;
            session.set_loop_region(Ticks::ZERO, BAR);
            session.set_loop_enabled(true);
            session.save_as(&root.join("Sketch.auris"))?;
        }
        if !session.open(&document)?.is_empty() {
            return Err("The sketch has missing assets".into());
        }
        let [track] = session.project().tracks.as_slice() else {
            return Err("The sketch needs one piano track".into());
        };
        let TrackKind::Instrument(instrument) = &track.kind else {
            return Err("The sketch needs one piano track".into());
        };
        let [clip] = instrument.clips.as_slice() else {
            return Err("The sketch needs one piano clip".into());
        };
        let clip = clip.id;
        Ok(Self {
            session,
            clip,
            document,
        })
    }

    pub(super) fn notes(&self) -> impl Iterator<Item = (i64, u8)> + '_ {
        self.session
            .midi_clip(self.clip)
            .into_iter()
            .flat_map(|clip| &clip.notes)
            .map(|note| (note.start.raw() / STEP_TICKS, note.pitch))
    }

    pub(super) fn toggle(&mut self, step: i32, pitch: i32) -> Result<()> {
        let step = i64::from(step);
        if !(0..STEPS).contains(&step) || !(60..72).contains(&pitch) {
            return Err("Note lies outside the piano roll".into());
        }
        let start = Ticks(step * STEP_TICKS);
        let pitch = pitch as u8;
        let clip = self
            .session
            .midi_clip(self.clip)
            .ok_or("Missing piano clip")?;
        let existing = clip
            .notes
            .iter()
            .position(|note| note.start == start && note.pitch == pitch);
        if let Some(index) = existing {
            self.session.remove_notes(self.clip, &[index])?;
        } else {
            self.session
                .add_note(self.clip, Note::new(pitch, start, Ticks(STEP_TICKS)))?;
        }
        Ok(())
    }

    pub(super) fn undo(&mut self) {
        self.session.undo();
    }

    pub(super) fn redo(&mut self) {
        self.session.redo();
    }

    pub(super) fn save(&mut self) -> Result<()> {
        if self.session.is_dirty() {
            self.session.save(&self.document)?;
        }
        Ok(())
    }

    pub(super) fn export_project(&mut self, destination: &Path) -> Result<()> {
        self.save()?;
        std::fs::copy(&self.document, destination)?;
        Ok(())
    }

    pub(super) fn export_wave(&mut self, destination: &Path) -> Result<()> {
        let project = self.session.project();
        let end = project
            .tempo_map
            .ticks_to_samples(BAR, project.sample_rate)
            .raw();
        self.session.render_job().render_to_wav(
            destination,
            &Default::default(),
            &OfflineOptions::default().with_range(0, end),
            &mut Default::default(),
        )?;
        Ok(())
    }

    #[cfg(target_os = "android")]
    pub(super) fn play(&mut self) -> Result<()> {
        self.session.set_audio_suspended(false)?;
        if !self.session.audio_status().running {
            self.session.set_audio_suspended(true)?;
            return Err("Audio output is unavailable".into());
        }
        self.session.seek(Ticks::ZERO);
        self.session.play();
        Ok(())
    }

    #[cfg(target_os = "android")]
    pub(super) fn stop(&mut self) -> Result<()> {
        self.session.set_audio_suspended(true)?;
        Ok(())
    }

    #[cfg(target_os = "android")]
    pub(super) fn suspend(&mut self) -> Result<()> {
        let stopped = self.stop();
        self.save()?;
        stopped
    }

    #[cfg(target_os = "android")]
    pub(super) fn snapshot(&mut self) -> serde_json::Value {
        self.session.poll();
        let playing = self.session.is_playing();
        let step = playing.then(|| self.session.playhead().raw() / STEP_TICKS);
        serde_json::json!({
            "notes": self.notes().collect::<Vec<_>>(),
            "undo": self.session.can_undo(),
            "redo": self.session.can_redo(),
            "dirty": self.session.is_dirty(),
            "step": step,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sketch_edits_round_trip_and_render_the_whole_bar() {
        let temp = tempfile::tempdir().unwrap();
        let mut editor = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        assert!(!editor.session.can_undo());
        assert!(editor.toggle(16, 60).is_err());
        editor.toggle(0, 60).unwrap();
        editor.toggle(15, 71).unwrap();
        editor.toggle(0, 60).unwrap();
        editor.undo();
        assert_eq!(editor.notes().count(), 2);
        editor.redo();
        assert!(editor.notes().eq([(15, 71)]));
        editor.undo();
        editor.save().unwrap();
        let copy = temp.path().join("Copy.auris");
        editor.export_project(&copy).unwrap();
        let mut exported = Session::new(SessionOptions::headless()).unwrap();
        exported.open(&copy).unwrap();
        assert_eq!(exported.midi_clip(editor.clip).unwrap().notes.len(), 2);

        let mut reopened = Editor::open(temp.path(), SessionOptions::headless()).unwrap();
        assert!(reopened.notes().eq([(0, 60), (15, 71)]));
        let output = temp.path().join("Sketch.wav");
        reopened.export_wave(&output).unwrap();
        let mut wav = hound::WavReader::open(output).unwrap();
        assert_eq!(wav.duration(), 96_000);
        assert_eq!(wav.spec().channels, 2);
        assert!(wav.samples::<i32>().any(|sample| sample.unwrap() != 0));
    }
}
