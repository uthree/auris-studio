//! The common door every singing engine presents to the session.

use std::path::Path;

use auris_core::synthesis::{
    EvidenceSource, IdentityEvidence, SynthesisComponent, SynthesisIdentity, SynthesisProvenance,
    SynthesisSeedSupport,
};
use auris_vocal::{SingerFrames, SingerScore};
use sha2::{Digest, Sha256};

use crate::{Acceleration, CurveGenerator, CurveSources, SingError, VoiceInfo};

/// The waveform and optional backend pitch produced by one synthesis call.
#[derive(Clone, Debug, Default)]
pub struct SingingRender {
    /// Immutable evidence captured for this exact performance.
    pub provenance: Option<Box<SynthesisProvenance>>,
    /// Mono waveform at the voice's sample rate.
    pub samples: Vec<f32>,
    /// Pitch after musical edits, with decoder context removed just like the audio.
    pub backend_pitch: Option<auris_core::SingerPitch>,
}

/// A singing engine understood by Auris Studio.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum BackendKind {
    /// An OpenUtau-compatible DiffSinger voicebank.
    DiffSinger,
    /// A running VOICEVOX Engine reached through its HTTP API.
    Voicevox,
    /// A LeapSinger acoustic ONNX model paired with an NHVSing vocoder.
    LeapSinger,
}

impl BackendKind {
    /// Identifies a supported entry file by name without opening it.
    pub fn from_path(path: &Path) -> Option<Self> {
        if path
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case("dsconfig.yaml"))
        {
            Some(Self::DiffSinger)
        } else if path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.to_ascii_lowercase().ends_with(".voicevox.json"))
        {
            Some(Self::Voicevox)
        } else if path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.to_ascii_lowercase().ends_with(".leapsinger.json"))
        {
            Some(Self::LeapSinger)
        } else {
            None
        }
    }

    /// The score corrections this backend consumes during synthesis.
    pub fn capabilities(self) -> VoiceCapabilities {
        let direct_phonemes = self != Self::Voicevox;
        VoiceCapabilities {
            manual_phonemes: direct_phonemes,
            phoneme_timing: direct_phonemes,
            tension: self == Self::Voicevox,
            curves: match self {
                Self::Voicevox => crate::voicevox::VoicevoxBackend::SOURCES,
                Self::DiffSinger | Self::LeapSinger => CurveSources::default(),
            },
        }
    }
}

/// Editable vocal details that a synthesis backend can honour.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct VoiceCapabilities {
    /// Who supplies each curve's acoustic articulation during synthesis.
    pub curves: CurveSources,
    /// Whether manually corrected IPA phonemes affect the voice's pronunciation.
    pub manual_phonemes: bool,
    /// Whether per-phoneme duration pins affect the voice's pronunciation timing.
    pub phoneme_timing: bool,
    /// Whether per-frame vocal tension curves affect synthesis.
    pub tension: bool,
}

impl Default for VoiceCapabilities {
    fn default() -> Self {
        Self {
            curves: CurveSources::default(),
            manual_phonemes: true,
            phoneme_timing: true,
            tension: false,
        }
    }
}

/// The backend contract: metadata, frame curves and an optional note score in; mono waveform out.
///
/// Implementations may use one model or a pipeline of models. They are always called off the
/// realtime audio thread. The trait is public so another engine can be added without teaching
/// the session or its frontends about that engine's files and tensors.
pub trait SingingBackend: Send {
    /// Component identities observed for the current synthesis, without copying model files.
    fn synthesis_identity(&mut self, speaker: u32) -> SynthesisIdentity {
        local_identity(self.kind(), self.info(), speaker)
    }
    /// Whether this backend actually consumes the supplied seed.
    fn seed_support(&self) -> SynthesisSeedSupport {
        SynthesisSeedSupport::Unknown
    }
    /// Numeric and symbolic inference settings, excluding paths, URLs and credentials.
    fn synthesis_settings(&self, _speaker: u32) -> std::collections::BTreeMap<String, String> {
        std::collections::BTreeMap::new()
    }
    /// Sings with optional acoustic pitch for display alongside the host's contour.
    /// Backends with pitch prediction override this and return the decoded performance's
    /// pitch on the input frame clock. Waveform-only backends use the default.
    fn sing_render_with(
        &mut self,
        frames: &SingerFrames,
        score: Option<&SingerScore>,
        speaker: u32,
        seed: u64,
        progress: &mut dyn FnMut(usize, usize) -> bool,
    ) -> Result<SingingRender, SingError> {
        self.sing_with(frames, score, speaker, seed, progress)
            .map(|samples| SingingRender {
                provenance: None,
                samples,
                backend_pitch: None,
            })
    }
    /// Which file format and inference pipeline this backend implements.
    fn kind(&self) -> BackendKind;
    /// Capabilities of this loaded model, overriding format defaults when needed.
    ///
    /// A model with an optional curve predictor can report its own sources here.
    /// Curve generators should use `CurveGenerator::curve_sources` in this result.
    fn capabilities(&self) -> VoiceCapabilities {
        self.kind().capabilities()
    }
    /// The voice information shared with the document and frontends.
    fn info(&self) -> &VoiceInfo;
    /// What processor preference the backend was opened with.
    fn acceleration(&self) -> Acceleration;
    /// Whether a GPU provider is currently engaged.
    fn on_gpu(&self) -> bool;
    /// The entry file used to open this voice.
    fn path(&self) -> &Path;
    /// Whether this already-loaded voice is safe to reuse for background synthesis.
    ///
    /// Implementations override
    /// this for child paths or service URLs that an explicit load was allowed to use.
    fn automatic_access_safe(&self) -> bool {
        true
    }
    /// Saved VOICEVOX query and decoder IDs for this speaker, if applicable.
    fn voicevox_style_ids(&self, _speaker: u32) -> Option<(u32, u32)> {
        None
    }
    /// Whether this voice uses the in-process Android CORE model library.
    fn uses_voicevox_core(&self) -> bool {
        false
    }
    /// The HTTP Engine URL and preferred melody query style ID for a VOICEVOX connection.
    fn voicevox_connection(&self) -> Option<(&str, u32)> {
        None
    }
    /// Appends additional VOICEVOX `(name, query_style_id, decode_style_id)` entries discovered
    /// from the live Engine, skipping duplicates. Returns how many new styles were added.
    fn merge_voicevox_styles(&mut self, _extra: Vec<(String, u32, u32)>) -> usize {
        0
    }
    /// Sings frames, reporting progress as `(completed chunks, total chunks)`.
    ///
    /// Sample score-bearing frames with the sources in [`Self::capabilities`]: host-owned
    /// arrays are acoustic features, backend-owned arrays are musical controls. A predictor
    /// resolves those controls through [`crate::CurveGenerator::prepare_curves`].
    fn sing_with(
        &mut self,
        frames: &SingerFrames,
        score: Option<&SingerScore>,
        speaker: u32,
        seed: u64,
        progress: &mut dyn FnMut(usize, usize) -> bool,
    ) -> Result<Vec<f32>, SingError>;
}

/// A loaded voice whose concrete synthesis engine is selected from its entry file.
pub struct VoiceModel {
    backend: Box<dyn SingingBackend>,
    configuration_sha256: IdentityEvidence,
}

impl VoiceModel {
    /// Renders a score, retaining any backend pitch alongside its mono audio.
    pub fn sing_render_with(
        &mut self,
        frames: &SingerFrames,
        score: &SingerScore,
        speaker: u32,
        seed: u64,
        mut progress: impl FnMut(usize, usize) -> bool,
    ) -> Result<SingingRender, SingError> {
        let input = serde_json::to_vec(&(
            "auris-singing-input-v1",
            frames,
            score,
            speaker,
            seed,
            self.backend.info().sample_rate,
        ))
        .map_err(|e| SingError::Inference(e.to_string()))?;
        let mut render =
            self.backend
                .sing_render_with(frames, Some(score), speaker, seed, &mut progress)?;
        let mut output = Sha256::new();
        for sample in &render.samples {
            output.update(sample.to_le_bytes());
        }
        let mut settings = self.backend.synthesis_settings(speaker);
        if matches!(
            self.backend.kind(),
            BackendKind::DiffSinger | BackendKind::LeapSinger
        ) {
            record_voice_labels(&mut settings, self.backend.info(), speaker);
        }
        settings.extend(std::collections::BTreeMap::from([
            (
                "acceleration".into(),
                format!("{:?}", self.backend.acceleration()),
            ),
            ("on_gpu".into(), self.backend.on_gpu().to_string()),
            (
                "identity_observation".into(),
                if self.backend.kind() == BackendKind::Voicevox {
                    "after_synthesis_server_declaration"
                } else {
                    "loaded_local_metadata"
                }
                .into(),
            ),
            (
                "sample_rate".into(),
                self.backend.info().sample_rate.to_string(),
            ),
            ("hop_seconds".into(), frames.hop_seconds.to_string()),
            ("speaker_index".into(), speaker.to_string()),
            (
                "sample_encoding".into(),
                "mono_float32_little_endian".into(),
            ),
        ]));
        render.provenance = Some(Box::new(SynthesisProvenance {
            schema_version: 1,
            identity: self.backend.synthesis_identity(speaker),
            configuration_sha256: self.configuration_sha256.clone(),
            settings,
            seed,
            seed_support: self.backend.seed_support(),
            input_sha256: hex_digest(Sha256::digest(input)),
            output_audio_sha256: hex_digest(output.finalize()),
            output_wav_sha256: None,
        }));
        Ok(render)
    }
    /// Wraps an engine implementation, including its model-specific capabilities.
    pub fn from_backend(backend: impl SingingBackend + 'static) -> Self {
        Self {
            backend: Box::new(backend),
            configuration_sha256: IdentityEvidence::default(),
        }
    }

    /// Capabilities reported by the loaded model rather than inferred from its file name.
    pub fn capabilities(&self) -> VoiceCapabilities {
        self.backend.capabilities()
    }

    /// Opens DiffSinger `dsconfig.yaml`, a `.voicevox.json` connection,
    /// or `.leapsinger.json` voicebank manifest.
    pub fn load(path: &Path, acceleration: Acceleration) -> Result<Self, SingError> {
        Self::load_with_access(path, acceleration, false)
    }

    /// Opens a voice for work triggered by a document rather than a fresh user action.
    ///
    /// In this mode the entry and each existing ancestor must not be a symlink or Windows reparse
    /// point, a manifest may only name resources below its voicebank folder, and a VOICEVOX
    /// connection may only address the loopback host. Rejection happens before the entry,
    /// subordinate file or HTTP service is opened.
    pub fn load_for_automatic_access(
        path: &Path,
        acceleration: Acceleration,
    ) -> Result<Self, SingError> {
        let path = crate::validate_automatic_voice_entry(path)?;
        Self::load_with_access(&path, acceleration, true)
    }

    fn load_with_access(
        path: &Path,
        acceleration: Acceleration,
        automatic: bool,
    ) -> Result<Self, SingError> {
        let configuration_sha256 = hash_artifact(path);
        let backend: Box<dyn SingingBackend> =
            match BackendKind::from_path(path).ok_or(SingError::NotAVoice)? {
                BackendKind::DiffSinger => Box::new(crate::diffsinger::DiffSingerBackend::load(
                    path,
                    acceleration,
                    automatic,
                )?),
                BackendKind::Voicevox => Box::new(crate::voicevox::VoicevoxBackend::load(
                    path,
                    acceleration,
                    automatic,
                )?),
                BackendKind::LeapSinger => Box::new(crate::leapsinger::LeapSingerBackend::load(
                    path,
                    acceleration,
                    automatic,
                )?),
            };
        if hash_artifact(path) != configuration_sha256 {
            return Err(SingError::Metadata(
                "Voice configuration changed while loading".into(),
            ));
        }
        Ok(Self {
            backend,
            configuration_sha256,
        })
    }

    /// Which synthesis engine owns this voice.
    pub fn backend_kind(&self) -> BackendKind {
        self.backend.kind()
    }

    /// The model's own account of itself.
    pub fn info(&self) -> &VoiceInfo {
        self.backend.info()
    }

    /// What [`Self::load`] was asked to run this voice on.
    pub fn acceleration(&self) -> Acceleration {
        self.backend.acceleration()
    }

    /// Whether a GPU provider is in the active inference sessions.
    pub fn on_gpu(&self) -> bool {
        self.backend.on_gpu()
    }

    /// Where the voice was loaded from.
    pub fn path(&self) -> &Path {
        self.backend.path()
    }

    /// Whether this loaded voice may be reused for background synthesis without reopening it.
    ///
    /// An explicitly loaded manifest can legitimately point outside its folder or at a remote
    /// VOICEVOX Engine. The cache must still ask this before an automatic render reuses it.
    pub fn automatic_access_safe(&self) -> bool {
        self.backend.automatic_access_safe()
    }

    /// Return the query and decoder IDs from the loaded connection without opening it again.
    pub fn voicevox_style_ids(&self, speaker: u32) -> Option<(u32, u32)> {
        self.backend.voicevox_style_ids(speaker)
    }

    /// Whether this connection needs the app's local CORE model installation.
    pub fn uses_voicevox_core(&self) -> bool {
        self.backend.uses_voicevox_core()
    }

    /// The HTTP Engine URL and preferred melody query style ID for a VOICEVOX connection.
    pub fn voicevox_connection(&self) -> Option<(&str, u32)> {
        self.backend.voicevox_connection()
    }

    /// Appends additional VOICEVOX `(name, query_style_id, decode_style_id)` entries discovered
    /// from the live Engine, skipping duplicates. Returns how many new styles were added.
    pub fn merge_voicevox_styles(&mut self, extra: Vec<(String, u32, u32)>) -> usize {
        self.backend.merge_voicevox_styles(extra)
    }

    /// Sings frames and returns mono samples at [`VoiceInfo::sample_rate`].
    pub fn sing(
        &mut self,
        frames: &SingerFrames,
        speaker: u32,
        seed: u64,
    ) -> Result<Vec<f32>, SingError> {
        self.sing_with(frames, speaker, seed, |_, _| true)
    }

    /// [`Self::sing`], reporting each completed inference chunk.
    pub fn sing_with(
        &mut self,
        frames: &SingerFrames,
        speaker: u32,
        seed: u64,
        mut progress: impl FnMut(usize, usize) -> bool,
    ) -> Result<Vec<f32>, SingError> {
        self.backend
            .sing_with(frames, None, speaker, seed, &mut progress)
    }

    /// Sings a note-level score, using its parallel frame curves where the backend supports it.
    ///
    /// Sample the parallel frames with [`auris_vocal::render_frames_with_sources`] and this
    /// model's [`Self::capabilities`], so predicted articulation receives only musical edits.
    pub fn sing_score(
        &mut self,
        frames: &SingerFrames,
        score: &SingerScore,
        speaker: u32,
        seed: u64,
    ) -> Result<Vec<f32>, SingError> {
        self.sing_score_with(frames, score, speaker, seed, |_, _| true)
    }

    /// [`Self::sing_score`], reporting progress as the backend advances.
    pub fn sing_score_with(
        &mut self,
        frames: &SingerFrames,
        score: &SingerScore,
        speaker: u32,
        seed: u64,
        mut progress: impl FnMut(usize, usize) -> bool,
    ) -> Result<Vec<f32>, SingError> {
        self.backend
            .sing_with(frames, Some(score), speaker, seed, &mut progress)
    }
}

fn hex_digest(bytes: impl AsRef<[u8]>) -> String {
    bytes
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub(crate) fn hash_artifact(path: &Path) -> IdentityEvidence {
    use std::io::Read;
    let hash = (|| -> std::io::Result<String> {
        let mut file = std::fs::File::open(path)?;
        let mut digest = Sha256::new();
        let mut buffer = [0u8; 65536];
        loop {
            let count = file.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            digest.update(&buffer[..count]);
        }
        Ok(hex_digest(digest.finalize()))
    })()
    .ok();
    IdentityEvidence::new(hash.as_deref(), EvidenceSource::LocalHash)
}

pub(crate) fn model_component(path: &Path) -> SynthesisComponent {
    SynthesisComponent {
        id: IdentityEvidence::new(
            path.file_name().and_then(|p| p.to_str()),
            EvidenceSource::LocalObservation,
        ),
        sha256: hash_artifact(path),
        ..Default::default()
    }
}

pub(crate) fn observe_model_metadata(
    component: &mut SynthesisComponent,
    session: &ort::session::Session,
) {
    if let Ok(metadata) = session.metadata() {
        let name =
            IdentityEvidence::new(metadata.name().as_deref(), EvidenceSource::LocalObservation);
        if name.value.is_some() {
            component.id = name;
        }
        component.version = IdentityEvidence::new(
            metadata
                .version()
                .map(|version| version.to_string())
                .as_deref(),
            EvidenceSource::LocalObservation,
        );
    }
}

pub(crate) fn local_identity(
    kind: BackendKind,
    info: &VoiceInfo,
    speaker: u32,
) -> SynthesisIdentity {
    static BUILD: std::sync::OnceLock<IdentityEvidence> = std::sync::OnceLock::new();
    let build = BUILD
        .get_or_init(|| {
            std::env::current_exe()
                .ok()
                .map(|path| hash_artifact(&path))
                .unwrap_or_default()
        })
        .clone();
    let backend = match kind {
        BackendKind::DiffSinger => "diffsinger",
        BackendKind::Voicevox => "voicevox",
        BackendKind::LeapSinger => "leapsinger",
    };
    SynthesisIdentity {
        backend: backend.into(),
        engine: SynthesisComponent {
            id: IdentityEvidence::new(Some("auris-singer"), EvidenceSource::LocalObservation),
            version: IdentityEvidence::new(
                Some(env!("CARGO_PKG_VERSION")),
                EvidenceSource::LocalObservation,
            ),
            build,
            ..Default::default()
        },
        speaker: SynthesisComponent {
            id: IdentityEvidence::new(Some(&speaker.to_string()), EvidenceSource::LocalObservation),
            ..Default::default()
        },
        model: SynthesisComponent {
            id: IdentityEvidence::new(
                info.voice.as_ref().map(|v| v.name.as_str()),
                EvidenceSource::LocalObservation,
            ),
            version: IdentityEvidence::new(
                info.voice.as_ref().map(|v| v.version.as_str()),
                EvidenceSource::LocalObservation,
            ),
            ..Default::default()
        },
        ..Default::default()
    }
}

// Capture the names from the model that actually rendered this take.
fn record_voice_labels(
    settings: &mut std::collections::BTreeMap<String, String>,
    info: &VoiceInfo,
    speaker: u32,
) {
    let selected = info
        .speaker_to_id
        .iter()
        .find(|(_, id)| **id == speaker)
        .map(|(name, _)| name.as_str());
    for (key, label) in [
        ("voice_display_name", Some(info.display_name())),
        ("voice_speaker_name", selected),
    ] {
        if let Some(name) = label
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.len() <= 512 && !s.contains(char::is_control))
        {
            settings.insert(key.into(), name.into());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;

    struct TestPredictor(VoiceInfo);

    fn temp_entry_root() -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        crate::limits::test_temp_dir().join(format!(
            "auris-singer-entry-policy-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ))
    }

    fn create_directory_redirect(target: &Path, link: &Path) {
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(target, link).unwrap();
        }
        #[cfg(windows)]
        {
            let output = std::process::Command::new("cmd")
                .args(["/D", "/C", "mklink", "/J"])
                .arg(link)
                .arg(target)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "could not create the junction fixture: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }

    fn remove_directory_redirect(link: &Path) {
        #[cfg(unix)]
        std::fs::remove_file(link).unwrap();
        #[cfg(windows)]
        std::fs::remove_dir(link).unwrap();
    }

    impl SingingBackend for TestPredictor {
        fn kind(&self) -> BackendKind {
            BackendKind::DiffSinger
        }
        fn capabilities(&self) -> VoiceCapabilities {
            let mut capabilities = self.kind().capabilities();
            capabilities.curves.pitch = crate::CurveSource::Backend;
            capabilities
        }
        fn info(&self) -> &VoiceInfo {
            &self.0
        }
        fn acceleration(&self) -> Acceleration {
            Acceleration::Cpu
        }
        fn on_gpu(&self) -> bool {
            false
        }
        fn path(&self) -> &Path {
            Path::new("dsconfig.yaml")
        }
        fn sing_with(
            &mut self,
            _: &SingerFrames,
            _: Option<&SingerScore>,
            _: u32,
            _: u64,
            _: &mut dyn FnMut(usize, usize) -> bool,
        ) -> Result<Vec<f32>, SingError> {
            panic!("reading capabilities must not run inference")
        }
    }

    #[test]
    fn rendered_labels_follow_the_speaker_id_and_skip_missing_names() {
        let info=serde_json::from_value(serde_json::json!({
            "sample_rate":24000,"hop_length":256,"n_speakers":2,"speaker_to_id":{"Soft":1,"Bright":0},
            "voice":{"name":"Lead"},"symbols":["a"]
        })).unwrap();
        let mut settings = Default::default();
        super::record_voice_labels(&mut settings, &info, 1);
        assert_eq!(settings["voice_display_name"], "Lead");
        assert_eq!(settings["voice_speaker_name"], "Soft");
        settings.clear();
        super::record_voice_labels(&mut settings, &info, 7);
        assert!(!settings.contains_key("voice_speaker_name"));
    }

    #[test]
    fn a_loaded_model_can_override_format_curve_defaults() {
        let info = serde_json::from_value(serde_json::json!({
            "sample_rate": 24000, "hop_length": 256, "n_speakers": 1, "speaker_to_id": {}, "voice": null,
            "symbols": ["<sil>", "<unk>"]
        }))
        .unwrap();
        let model = VoiceModel::from_backend(TestPredictor(info));
        assert_eq!(model.backend_kind(), BackendKind::DiffSinger);
        assert_eq!(
            model.capabilities().curves.pitch,
            crate::CurveSource::Backend
        );
        assert_eq!(model.capabilities().curves.energy, crate::CurveSource::Host);
        assert_eq!(
            BackendKind::DiffSinger.capabilities().curves,
            CurveSources::default()
        );
    }

    #[test]
    fn capabilities_follow_the_backend_that_consumes_the_score() {
        for (entry, kind, phonemes) in [
            ("bank/DSCONFIG.YAML", BackendKind::DiffSinger, true),
            ("voice.VOICEVOX.JSON", BackendKind::Voicevox, false),
            ("voice.LEAPSINGER.JSON", BackendKind::LeapSinger, true),
        ] {
            let backend = BackendKind::from_path(Path::new(entry));
            assert_eq!(backend, Some(kind));
            assert_eq!(backend.unwrap().capabilities().manual_phonemes, phonemes);
            assert_eq!(backend.unwrap().capabilities().phoneme_timing, phonemes);
            let expected = if kind == BackendKind::Voicevox {
                crate::voicevox::VoicevoxBackend::SOURCES
            } else {
                CurveSources::default()
            };
            assert_eq!(backend.unwrap().capabilities().curves, expected);
        }
    }

    #[test]
    fn unsupported_entries_are_refused_before_opening_a_model() {
        for entry in ["voice.onnx", "voice.ONNX", "voice.json", "arbitrary.yaml"] {
            assert_eq!(BackendKind::from_path(Path::new(entry)), None);
            assert!(matches!(
                VoiceModel::load(Path::new(entry), Acceleration::Cpu),
                Err(SingError::NotAVoice)
            ));
        }
    }

    #[test]
    fn automatic_load_rejects_a_redirected_ancestor_without_changing_explicit_load() {
        let root = temp_entry_root();
        std::fs::create_dir(&root).unwrap();
        let target = root.join("target");
        let redirect = root.join("redirect");
        std::fs::create_dir(&target).unwrap();
        let target_entry = target.join("entry.voicevox.json");
        let entry = redirect.join("entry.voicevox.json");
        let manifest = serde_json::json!({
            "format_version": 1,
            "name": "Singer",
            "url": "http://127.0.0.1:50021",
            "sample_rate": 24_000,
            "frame_rate": 93.75,
            "styles": [{"name":"Style","query_style_id":1,"decode_style_id":2}],
        });
        std::fs::write(&target_entry, serde_json::to_vec(&manifest).unwrap()).unwrap();
        create_directory_redirect(&target, &redirect);

        let automatic_error =
            VoiceModel::load_for_automatic_access(&entry, Acceleration::Cpu).err();
        let explicit_error = VoiceModel::load(&entry, Acceleration::Cpu).err();

        remove_directory_redirect(&redirect);
        std::fs::remove_file(target_entry).unwrap();
        std::fs::remove_dir(target).unwrap();
        std::fs::remove_dir(root).unwrap();
        assert!(matches!(
            automatic_error,
            Some(SingError::UnsafeAutomaticAccess { .. })
        ));
        assert!(
            explicit_error.is_none(),
            "an explicit user load retains redirected-path compatibility: {explicit_error:?}"
        );
    }
}
