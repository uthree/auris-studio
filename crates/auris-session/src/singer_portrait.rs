//! Optional singer artwork, loaded independently of a voice's inference model.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use auris_core::TrackId;
use auris_singer::{BackendKind, PORTRAIT_MAX_BYTES, VoicePortrait, automatic_voicevox_url_safe};
use serde::Deserialize;

use crate::VoiceSetupError;
use crate::voice_setup::read_voicevox_connection;

const MAX_JSON_BYTES: usize = 2 * 1024 * 1024;
const MAX_ENGINE_ITEMS: usize = 4_096;
const MAX_ENGINE_IDENTIFIER_BYTES: usize = 512;
const MAX_ENGINE_RESOURCE_URL_BYTES: usize = 4_096;

/// A saved voice identity, suitable for caching an asynchronous artwork request.
///
/// This contains no model, file contents or image data. Compare it with the current source
/// before displaying a worker's result so a previous speaker's portrait cannot replace it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SingerPortraitSource {
    pub(crate) track: TrackId,
    pub(crate) path: PathBuf,
    pub(crate) backend: Option<BackendKind>,
    pub(crate) speaker: Option<String>,
    pub(crate) automatic: bool,
    /// An Engine style the connection file does not name yet, for a shelf row the Engine
    /// advertised; it takes the place of `speaker` when present.
    pub(crate) decode_style: Option<u32>,
}

impl SingerPortraitSource {
    /// Identifies a voice file and speaker before a singer track exists.
    ///
    /// Construction performs no I/O or model loading and is safe during view rendering.
    pub fn for_voice(path: PathBuf, speaker: Option<String>) -> Self {
        Self {
            track: TrackId(0),
            backend: BackendKind::from_path(&path),
            path,
            speaker,
            automatic: false,
            decode_style: None,
        }
    }

    /// Identifies a voice on the library shelf, for artwork fetched without a user action.
    ///
    /// Like a saved track's source, background access to a VOICEVOX Engine is limited to the
    /// loopback host: merely listing a voice must not contact a machine on the network.
    pub fn for_library_voice(path: PathBuf, speaker: Option<String>) -> Self {
        Self {
            automatic: true,
            ..Self::for_voice(path, speaker)
        }
    }

    /// Identifies one Engine style of a VOICEVOX shelf row that is not saved in its file yet.
    ///
    /// Automatic in the same way as [`Self::for_library_voice`].
    pub fn for_library_style(path: PathBuf, decode_style_id: u32) -> Self {
        Self {
            decode_style: Some(decode_style_id),
            ..Self::for_library_voice(path, None)
        }
    }

    /// The voice entry resolved against the project folder.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The singing backend whose artwork may be available.
    pub fn backend(&self) -> Option<BackendKind> {
        self.backend
    }

    /// The saved speaker selection, or `None` for the voice's first speaker.
    pub fn speaker(&self) -> Option<&str> {
        self.speaker.as_deref()
    }
}

/// An optional artwork request failed; this never changes synthesis or the saved voice.
#[derive(Debug, thiserror::Error)]
pub enum SingerPortraitError {
    /// The VOICEVOX connection file could not be read.
    #[error("{0}")]
    Connection(#[from] VoiceSetupError),
    /// The Engine could not provide the artwork.
    #[error("{0}")]
    Request(String),
    /// The response could not describe supported artwork.
    #[error("{0}")]
    Invalid(String),
}

/// Which of a speaker's images an artwork request wants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Artwork {
    /// The standing figure the inspector shows, falling back to the character's.
    Portrait,
    /// The square face a list row shows. Only a style has one, so there is no fallback.
    Icon,
}

/// Loads a voice's optional portrait without loading a model or accessing a session.
///
/// VOICEVOX resolves the saved
/// decoding style through `/singers`, then requests `/singer_info` in URL format to avoid
/// downloading icons and voice samples. A style portrait takes precedence over the character
/// portrait. HTTP requests have finite timeouts, bounded bodies and no redirects; resource
/// URLs must belong to the configured Engine's origin. Run this blocking work off the UI thread.
pub fn load_singer_portrait(
    source: &SingerPortraitSource,
) -> Result<Option<VoicePortrait>, SingerPortraitError> {
    load_artwork(source, Artwork::Portrait)
}

/// Loads a voice's optional square icon, the face a library row shows in place of its mark.
///
/// VOICEVOX gives every style an `icon` beside its optional `portrait`; this downloads the
/// decoding style's icon only, under the same limits as [`load_singer_portrait`]. A style
/// without one has no icon — the character portrait is a standing figure, and cropping it to
/// a face is not the frontend's call. DiffSinger and LeapSinger voices have none yet. Run
/// this blocking work off the UI thread.
pub fn load_singer_icon(
    source: &SingerPortraitSource,
) -> Result<Option<VoicePortrait>, SingerPortraitError> {
    load_artwork(source, Artwork::Icon)
}

fn load_artwork(
    source: &SingerPortraitSource,
    artwork: Artwork,
) -> Result<Option<VoicePortrait>, SingerPortraitError> {
    match source.backend {
        Some(BackendKind::DiffSinger | BackendKind::LeapSinger) | None => Ok(None),
        Some(BackendKind::Voicevox) => {
            let connection =
                read_voicevox_connection(&source.path, source.speaker.as_deref(), source.track)?;
            if auris_singer::is_voicevox_core(&connection.url) {
                return Ok(None);
            }
            if source.automatic && !automatic_voicevox_url_safe(&connection.url) {
                return Err(SingerPortraitError::Invalid(
                    "automatic VOICEVOX artwork access is limited to the loopback host".into(),
                ));
            }
            fetch_voicevox_artwork(
                &connection.url,
                source.decode_style.unwrap_or(connection.decode_style_id),
                artwork,
            )
        }
    }
}

#[derive(Deserialize)]
struct EngineSinger {
    speaker_uuid: String,
    styles: Vec<EngineStyle>,
}

#[derive(Deserialize)]
struct EngineStyle {
    id: u32,
}

#[derive(Deserialize)]
struct EngineSingerInfo {
    #[serde(default)]
    portrait: Option<String>,
    #[serde(default)]
    style_infos: Vec<EngineStyleInfo>,
}

#[derive(Deserialize)]
struct EngineStyleInfo {
    id: u32,
    #[serde(default)]
    portrait: Option<String>,
    #[serde(default)]
    icon: Option<String>,
}

impl crate::VoicevoxConnection {
    /// Fetch the selected portrait after the user confirms this exact Engine and speaker.
    /// Call on a worker thread. The connection file is never reopened during this request.
    pub fn fetch_confirmed_portrait(&self) -> Result<Option<VoicePortrait>, SingerPortraitError> {
        if auris_singer::is_voicevox_core(&self.url) {
            return Ok(None);
        }
        fetch_voicevox_artwork(&self.url, self.decode_style_id, Artwork::Portrait)
    }
}

#[cfg(test)]
fn fetch_voicevox_portrait(
    root: &str,
    decode_style: u32,
) -> Result<Option<VoicePortrait>, SingerPortraitError> {
    fetch_voicevox_artwork(root, decode_style, Artwork::Portrait)
}

fn fetch_voicevox_artwork(
    root: &str,
    decode_style: u32,
    artwork: Artwork,
) -> Result<Option<VoicePortrait>, SingerPortraitError> {
    let root = root.trim().trim_end_matches('/');
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(3)))
        .max_redirects(0)
        .build()
        .into();
    let singers: Vec<EngineSinger> = read_json(agent.get(&format!("{root}/singers")))?;
    validate_engine_singers(&singers)?;
    let Some(singer) = singers
        .iter()
        .find(|singer| singer.styles.iter().any(|style| style.id == decode_style))
    else {
        return Ok(None);
    };
    let info: EngineSingerInfo = read_json(
        agent
            .get(&format!("{root}/singer_info"))
            .query("speaker_uuid", &singer.speaker_uuid)
            .query("resource_format", "url"),
    )?;
    validate_engine_singer_info(&info)?;
    let style = info
        .style_infos
        .iter()
        .find(|style| style.id == decode_style);
    let candidates: Vec<&str> = match artwork {
        Artwork::Portrait => style
            .and_then(|style| style.portrait.as_deref())
            .into_iter()
            .chain(info.portrait.as_deref())
            .collect(),
        Artwork::Icon => style
            .and_then(|style| style.icon.as_deref())
            .into_iter()
            .collect(),
    };
    let mut last_error = None;
    for resource in candidates {
        if resource.is_empty() {
            continue;
        }
        match read_engine_image(&agent, root, resource) {
            Ok(Some(portrait)) => return Ok(Some(portrait)),
            Ok(None) => {}
            Err(error) => last_error = Some(error),
        }
    }
    match last_error {
        Some(error) => Err(error),
        None => Ok(None),
    }
}

fn validate_engine_singers(singers: &[EngineSinger]) -> Result<(), SingerPortraitError> {
    if singers.len() > MAX_ENGINE_ITEMS {
        return Err(SingerPortraitError::Invalid(format!(
            "VOICEVOX artwork listed more than {MAX_ENGINE_ITEMS} singers"
        )));
    }
    let mut styles = 0usize;
    for singer in singers {
        if singer.speaker_uuid.trim().is_empty()
            || singer.speaker_uuid.len() > MAX_ENGINE_IDENTIFIER_BYTES
            || singer.speaker_uuid.chars().any(char::is_control)
        {
            return Err(SingerPortraitError::Invalid(
                "VOICEVOX artwork supplied an invalid speaker identifier".into(),
            ));
        }
        styles = styles
            .checked_add(singer.styles.len())
            .filter(|styles| *styles <= MAX_ENGINE_ITEMS)
            .ok_or_else(|| {
                SingerPortraitError::Invalid(format!(
                    "VOICEVOX artwork listed more than {MAX_ENGINE_ITEMS} styles"
                ))
            })?;
    }
    Ok(())
}

fn validate_engine_singer_info(info: &EngineSingerInfo) -> Result<(), SingerPortraitError> {
    if info.style_infos.len() > MAX_ENGINE_ITEMS {
        return Err(SingerPortraitError::Invalid(format!(
            "VOICEVOX artwork listed more than {MAX_ENGINE_ITEMS} style portraits"
        )));
    }
    for resource in info.portrait.iter().chain(
        info.style_infos
            .iter()
            .flat_map(|style| style.portrait.iter().chain(style.icon.iter())),
    ) {
        // Embedded legacy PNG data is bounded by the enclosing JSON response and again by
        // VoicePortrait's decoded limit. URL-form resources need a separate practical bound.
        if (!resource.starts_with("iVBOR") && resource.len() > MAX_ENGINE_RESOURCE_URL_BYTES)
            || resource.chars().any(char::is_control)
        {
            return Err(SingerPortraitError::Invalid(
                "VOICEVOX artwork supplied an oversized or unprintable resource URL".into(),
            ));
        }
    }
    Ok(())
}

fn read_engine_image(
    agent: &ureq::Agent,
    root: &str,
    resource: &str,
) -> Result<Option<VoicePortrait>, SingerPortraitError> {
    // Older Engines may ignore resource_format and keep returning an embedded PNG.
    if resource.starts_with("iVBOR") {
        return Ok(VoicePortrait::from_base64("image/png", resource).filter(is_png));
    }
    let engine = url::Url::parse(&format!("{root}/"))
        .map_err(|error| SingerPortraitError::Invalid(error.to_string()))?;
    let image = engine
        .join(resource)
        .map_err(|error| SingerPortraitError::Invalid(error.to_string()))?;
    if image.origin() != engine.origin()
        || !matches!(image.scheme(), "http" | "https")
        || !image.username().is_empty()
        || image.password().is_some()
    {
        return Err(SingerPortraitError::Invalid(
            "VOICEVOX portrait URL must belong to the configured Engine".into(),
        ));
    }
    let bytes = read_response(agent.get(image.as_str()), PORTRAIT_MAX_BYTES)?;
    Ok(VoicePortrait::from_bytes("image/png", bytes).filter(is_png))
}

fn is_png(portrait: &VoicePortrait) -> bool {
    portrait.bytes().starts_with(b"\x89PNG\r\n\x1a\n")
}

fn read_json<T: serde::de::DeserializeOwned>(
    request: ureq::RequestBuilder<ureq::typestate::WithoutBody>,
) -> Result<T, SingerPortraitError> {
    let bytes = read_response(request, MAX_JSON_BYTES)?;
    serde_json::from_slice(&bytes)
        .map_err(|error| SingerPortraitError::Invalid(format!("VOICEVOX artwork: {error}")))
}

fn read_response(
    request: ureq::RequestBuilder<ureq::typestate::WithoutBody>,
    limit: usize,
) -> Result<Vec<u8>, SingerPortraitError> {
    let response = request
        .call()
        .map_err(|error| SingerPortraitError::Request(format!("VOICEVOX artwork: {error}")))?;
    // ureq returns redirects as responses when following them is disabled.
    if !response.status().is_success() {
        return Err(SingerPortraitError::Request(format!(
            "VOICEVOX artwork returned status {}",
            response.status()
        )));
    }
    let length = response
        .headers()
        .get("Content-Length")
        .and_then(|length| length.to_str().ok())
        .and_then(|length| length.parse::<usize>().ok());
    if length.is_some_and(|length| length > limit) {
        return Err(SingerPortraitError::Invalid(
            "VOICEVOX artwork is too large".into(),
        ));
    }
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(length.unwrap_or_default().min(limit))
        .map_err(|_| {
            SingerPortraitError::Invalid("not enough memory to read VOICEVOX artwork".into())
        })?;
    response
        .into_body()
        .into_reader()
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| SingerPortraitError::Request(format!("VOICEVOX artwork: {error}")))?;
    if bytes.len() > limit {
        return Err(SingerPortraitError::Invalid(
            "VOICEVOX artwork is too large".into(),
        ));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Session;
    use std::io::Write;
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Instant;

    const SINGERS: &str = r#"[
        {"speaker_uuid":"teacher","styles":[{"id":6000}]},
        {"speaker_uuid":"performer","styles":[{"id":3001},{"id":3003}]}
    ]"#;
    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nselected style image";

    fn serve(responses: Vec<(String, Vec<u8>)>) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let root = format!("http://{}", listener.local_addr().unwrap());
        listener.set_nonblocking(true).unwrap();
        let worker = std::thread::spawn(move || {
            let mut paths = Vec::new();
            let deadline = Instant::now() + Duration::from_secs(5);
            for (headers, body) in responses {
                let mut stream = loop {
                    match listener.accept() {
                        Ok((stream, _)) => break stream,
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            assert!(Instant::now() < deadline, "artwork request did not arrive");
                            std::thread::sleep(Duration::from_millis(2));
                        }
                        Err(error) => panic!("artwork test server: {error}"),
                    }
                };
                // Windows can inherit the listener's nonblocking mode on accepted sockets.
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let mut request = Vec::new();
                while !request.windows(4).any(|bytes| bytes == b"\r\n\r\n") {
                    let mut chunk = [0; 1024];
                    let read = stream.read(&mut chunk).unwrap();
                    assert!(read > 0);
                    request.extend_from_slice(&chunk[..read]);
                }
                paths.push(
                    String::from_utf8(request)
                        .unwrap()
                        .lines()
                        .next()
                        .unwrap()
                        .to_string(),
                );
                write!(stream, "HTTP/1.1 {headers}\r\nConnection: close\r\n\r\n").unwrap();
                let _ = stream.write_all(&body);
            }
            paths
        });
        (root, worker)
    }

    fn ok(body: impl AsRef<[u8]>) -> (String, Vec<u8>) {
        let body = body.as_ref().to_vec();
        (format!("200 OK\r\nContent-Length: {}", body.len()), body)
    }

    #[test]
    fn portrait_follows_the_decoding_style_and_downloads_only_its_image() {
        let (root, server) = serve(vec![
            ok(SINGERS),
            ok(r#"{"portrait":"/_resources/main","style_infos":[
                {"id":3001,"portrait":"/_resources/other"},
                {"id":3003,"portrait":"/_resources/selected","voice_samples":["unused"]}
            ]}"#),
            ok(PNG),
        ]);
        let portrait = fetch_voicevox_portrait(&root, 3003).unwrap().unwrap();
        assert_eq!(portrait.mime(), "image/png");
        assert_eq!(portrait.bytes().as_ref(), PNG);
        assert_eq!(
            server.join().unwrap(),
            [
                "GET /singers HTTP/1.1",
                "GET /singer_info?speaker_uuid=performer&resource_format=url HTTP/1.1",
                "GET /_resources/selected HTTP/1.1",
            ]
        );
    }

    #[test]
    fn absent_or_invalid_style_artwork_uses_the_character_portrait() {
        for selected in ["null", "\"/_resources/broken\""] {
            let mut responses = vec![
                ok(SINGERS),
                ok(format!(
                    r#"{{"portrait":"_resources/main","style_infos":[{{"id":3003,"portrait":{selected}}}]}}"#
                )),
            ];
            if selected != "null" {
                responses.push(ok(b"not an image"));
            }
            responses.push(ok(PNG));
            let (root, server) = serve(responses);
            assert_eq!(
                fetch_voicevox_portrait(&root, 3003)
                    .unwrap()
                    .unwrap()
                    .bytes()
                    .as_ref(),
                PNG
            );
            assert_eq!(
                server.join().unwrap().last().unwrap(),
                "GET /_resources/main HTTP/1.1"
            );
        }
    }

    #[test]
    fn a_missing_style_or_portrait_does_not_request_unrelated_artwork() {
        let (root, server) = serve(vec![ok(SINGERS)]);
        assert!(fetch_voicevox_portrait(&root, 3999).unwrap().is_none());
        assert_eq!(server.join().unwrap().len(), 1);

        let (root, server) = serve(vec![
            ok(SINGERS),
            ok(r#"{"portrait":null,"style_infos":[]}"#),
        ]);
        assert!(fetch_voicevox_portrait(&root, 3003).unwrap().is_none());
        assert_eq!(server.join().unwrap().len(), 2);
    }

    #[test]
    fn artwork_urls_cannot_leave_the_configured_engine() {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .max_redirects(0)
            .build()
            .into();
        for resource in [
            "http://example.com/portrait.png",
            "//example.com/portrait.png",
            "http://127.0.0.1:50022/portrait.png",
            "file:///portrait.png",
            "http://name:password@127.0.0.1:50021/portrait.png",
        ] {
            assert!(matches!(
                read_engine_image(&agent, "http://127.0.0.1:50021", resource),
                Err(SingerPortraitError::Invalid(_))
            ));
        }
    }

    #[test]
    fn automatic_artwork_only_contacts_the_loopback_host() {
        for allowed in [
            "http://127.0.0.1:50021",
            "http://127.42.9.7:50021",
            "http://[::1]:50021",
        ] {
            assert!(automatic_voicevox_url_safe(allowed), "{allowed}");
        }
        for refused in [
            "http://localhost:50021",
            "http://example.com",
            "https://192.0.2.1:50021",
            "http://name:password@127.0.0.1:50021",
            "file:///tmp/voicevox",
            "not a URL",
        ] {
            assert!(!automatic_voicevox_url_safe(refused), "{refused}");
        }

        let file = VoiceFile::new("http://192.0.2.1:50021");
        let mut source = SingerPortraitSource::for_voice(file.0.clone(), None);
        source.automatic = true;
        assert!(matches!(
            load_singer_portrait(&source),
            Err(SingerPortraitError::Invalid(message))
                if message.contains("limited to the loopback host")
        ));
    }

    #[test]
    fn redirects_and_bodies_over_the_limit_are_refused() {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .max_redirects(0)
            .build()
            .into();
        let (root, server) = serve(vec![(
            "302 Found\r\nLocation: http://example.com/portrait.png\r\nContent-Length: 0".into(),
            vec![],
        )]);
        assert!(matches!(
            read_response(agent.get(&root), 8),
            Err(SingerPortraitError::Request(_))
        ));
        server.join().unwrap();

        for headers in ["200 OK\r\nContent-Length: 9", "200 OK"] {
            let (root, server) = serve(vec![(headers.into(), vec![0; 9])]);
            assert!(matches!(
                read_response(agent.get(&root), 8),
                Err(SingerPortraitError::Invalid(_))
            ));
            server.join().unwrap();
        }
    }

    #[test]
    fn engine_artwork_catalogues_have_explicit_collection_and_text_bounds() {
        let mut styles = (0..MAX_ENGINE_ITEMS)
            .map(|id| EngineStyle { id: id as u32 })
            .collect::<Vec<_>>();
        let singer = EngineSinger {
            speaker_uuid: "x".repeat(MAX_ENGINE_IDENTIFIER_BYTES),
            styles,
        };
        assert!(validate_engine_singers(std::slice::from_ref(&singer)).is_ok());

        styles = singer.styles;
        styles.push(EngineStyle { id: u32::MAX });
        assert!(
            validate_engine_singers(&[EngineSinger {
                speaker_uuid: "speaker".into(),
                styles,
            }])
            .is_err()
        );
        assert!(
            validate_engine_singers(&[EngineSinger {
                speaker_uuid: "x".repeat(MAX_ENGINE_IDENTIFIER_BYTES + 1),
                styles: Vec::new(),
            }])
            .is_err()
        );

        let mut info = EngineSingerInfo {
            portrait: Some("/portrait.png".into()),
            style_infos: (0..MAX_ENGINE_ITEMS)
                .map(|id| EngineStyleInfo {
                    id: id as u32,
                    portrait: None,
                    icon: None,
                })
                .collect(),
        };
        assert!(validate_engine_singer_info(&info).is_ok());
        info.portrait = Some("x".repeat(MAX_ENGINE_RESOURCE_URL_BYTES + 1));
        assert!(validate_engine_singer_info(&info).is_err());
        info.portrait = None;
        info.style_infos.push(EngineStyleInfo {
            id: u32::MAX,
            portrait: None,
            icon: None,
        });
        assert!(validate_engine_singer_info(&info).is_err());
    }

    struct VoiceFile(PathBuf);

    impl VoiceFile {
        fn new(root: &str) -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "auris-portrait-{}-{}.voicevox.json",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::write(
                &path,
                serde_json::json!({
                    "format_version": 1, "name": "Test voice", "url": root,
                    "styles": [
                        {"name":"First", "query_style_id":6000, "decode_style_id":3001},
                        {"name":"Selected", "query_style_id":6000, "decode_style_id":3003}
                    ]
                })
                .to_string(),
            )
            .unwrap();
            Self(path)
        }
    }

    impl Drop for VoiceFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    #[test]
    fn saved_source_never_reads_the_connection_or_waits_for_inference() {
        let file = VoiceFile::new("http://127.0.0.1:1");
        let mut session = Session::new(crate::SessionOptions::headless()).unwrap();
        let track = session.add_singer_track("Singer");
        assert!(session.singer_portrait_source(track).unwrap().is_none());
        session.set_singer_voice(track, Some(&file.0)).unwrap();
        let first = session.singer_portrait_source(track).unwrap().unwrap();
        session.set_singer_speaker(track, Some("Selected")).unwrap();
        let model = session.singer_voice_model(track).unwrap();
        let _inference = model.lock().unwrap();
        std::fs::remove_file(&file.0).unwrap();
        let selected = session.singer_portrait_source(track).unwrap().unwrap();
        assert_ne!(first, selected);
        assert_eq!(selected.speaker(), Some("Selected"));
        assert_eq!(selected.path(), file.0);
        assert_eq!(selected.backend(), Some(BackendKind::Voicevox));
    }

    #[test]
    fn confirmed_portrait_uses_the_displayed_engine_even_if_the_file_changes() {
        let (root, server) = serve(vec![
            ok(SINGERS),
            ok(r#"{"portrait":"/_resources/main","style_infos":[]}"#),
            ok(PNG),
        ]);
        let file = VoiceFile::new(&root);
        let connection = read_voicevox_connection(&file.0, Some("Selected"), TrackId(1)).unwrap();
        std::fs::write(&file.0, b"invalid").unwrap();
        let portrait = connection.fetch_confirmed_portrait().unwrap().unwrap();
        assert_eq!(portrait.bytes().as_ref(), PNG);
        assert!(server.join().unwrap()[1].contains("speaker_uuid=performer"));
    }

    #[test]
    fn a_detached_worker_reads_the_saved_style_without_loading_a_model() {
        let (root, server) = serve(vec![
            ok(SINGERS),
            ok(r#"{"portrait":"/_resources/main","style_infos":[]}"#),
            ok(PNG),
        ]);
        let file = VoiceFile::new(&root);
        let source = SingerPortraitSource::for_voice(file.0.clone(), Some("Selected".into()));
        assert_eq!(
            load_singer_portrait(&source)
                .unwrap()
                .unwrap()
                .bytes()
                .as_ref(),
            PNG
        );
        assert!(server.join().unwrap()[1].contains("speaker_uuid=performer"));
    }

    #[test]
    fn icon_is_the_decoding_style_face_and_never_the_standing_figure() {
        let (root, server) = serve(vec![
            ok(SINGERS),
            ok(r#"{"portrait":"/_resources/main","style_infos":[
                {"id":3001,"portrait":"/_resources/figure","icon":"/_resources/other"},
                {"id":3003,"portrait":"/_resources/figure","icon":"/_resources/face"}
            ]}"#),
            ok(PNG),
        ]);
        let file = VoiceFile::new(&root);
        let source =
            SingerPortraitSource::for_library_voice(file.0.clone(), Some("Selected".into()));
        let icon = load_singer_icon(&source).unwrap().unwrap();
        assert_eq!(icon.bytes().as_ref(), PNG);
        let requests = server.join().unwrap();
        assert_eq!(requests.len(), 3);
        assert!(
            requests[2].starts_with("GET /_resources/face "),
            "{requests:?}"
        );
    }

    #[test]
    fn a_style_without_an_icon_has_none_rather_than_the_portrait() {
        let (root, server) = serve(vec![
            ok(SINGERS),
            ok(r#"{"portrait":"/_resources/main","style_infos":[
                {"id":3003,"portrait":"/_resources/figure"}
            ]}"#),
        ]);
        let file = VoiceFile::new(&root);
        let source =
            SingerPortraitSource::for_library_voice(file.0.clone(), Some("Selected".into()));
        assert!(load_singer_icon(&source).unwrap().is_none());
        assert_eq!(server.join().unwrap().len(), 2, "no image is downloaded");
    }

    #[test]
    fn library_icons_only_contact_the_loopback_host() {
        let file = VoiceFile::new("http://192.0.2.1:50021");
        let source = SingerPortraitSource::for_library_voice(file.0.clone(), None);
        assert!(matches!(
            load_singer_icon(&source),
            Err(SingerPortraitError::Invalid(_))
        ));
    }
}
