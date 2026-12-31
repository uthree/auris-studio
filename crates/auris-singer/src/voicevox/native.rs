//! VOICEVOX CORE 0.16.4 C ABI. Only app-packaged libraries are loaded.
//! The synthesizer stays resident and calls are serialized off the audio thread.
use super::{MAX_TEXT_BYTES, SingError, Value};
use libloading::Library;
use std::{
    ffi::{CStr, CString, c_char, c_void},
    path::{Path, PathBuf},
    ptr::null_mut,
    sync::{Mutex, OnceLock},
};

type Handle = *mut c_void;
type Text = *const c_char;
type Code = i32;
type Result<T> = std::result::Result<T, SingError>;
#[repr(C)]
struct Options {
    acceleration: i32,
    threads: u16,
}
#[repr(C)]
struct RuntimeOptions {
    filename: Text,
}

static LIB: OnceLock<Library> = OnceLock::new();
static CORE: Mutex<Option<Core>> = Mutex::new(None);
static RENDER: std::sync::RwLock<()> = std::sync::RwLock::new(());
static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub(super) fn generation() -> u64 {
    GENERATION.load(std::sync::atomic::Ordering::Acquire)
}

pub(super) fn render_guard() -> Result<std::sync::RwLockReadGuard<'static, ()>> {
    RENDER
        .try_read()
        .map_err(|_| error("model library is changing"))
}

/// Whether the private model folder exists, including a damaged installation.
pub fn voicevox_core_installed() -> bool {
    ROOT.get().is_some_and(|root| root.is_dir())
}

/// An incomplete library must not advertise a derived singer catalog.
pub fn voicevox_core_missing_dictionary() -> bool {
    ROOT.get()
        .is_some_and(|root| super::missing_open_jtalk_file(&root.join("open_jtalk_dic")).is_some())
}

static ROOT: OnceLock<PathBuf> = OnceLock::new();

/// Set the private folder containing the dictionary and user-installed VVM files.
/// Called once by the app, never from a project or a voice manifest.
pub fn set_voicevox_core_directory(path: PathBuf) {
    let _ = ROOT.set(path);
}

fn error(reason: impl std::fmt::Display) -> SingError {
    SingError::Inference(format!("VOICEVOX CORE: {reason}"))
}

macro_rules! api {
    ($lib:expr, $name:literal, ($($arg:ty),*) -> $ret:ty) => {
        *$lib.get::<unsafe extern "C" fn($($arg),*) -> $ret>(concat!("voicevox_", $name, "\0").as_bytes()).map_err(error)?
    };
}

struct Owned(Handle, unsafe extern "C" fn(Handle));
impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: each successful constructor transfers one handle, paired with its deleter.
        unsafe { (self.1)(self.0) }
    }
}

struct Core {
    lib: &'static Library,
    synth: Owned,
    metas: Value,
}
// SAFETY: CORE supports cross-thread synthesizer access. CORE's mutex protects
// all calls and the library outlives the handle. No raw pointers escape.
unsafe impl Send for Core {}

fn check(code: Code) -> Result<()> {
    if code == 0 {
        Ok(())
    } else {
        // SAFETY: the code came from this loaded CORE. The C API returns a
        // borrowed, NUL-terminated UTF-8 description that lives with the library.
        if let Some(lib) = LIB.get() {
            let message = unsafe { api!(lib,"error_result_to_message",(Code)->Text)(code) };
            if !message.is_null() {
                let reason = unsafe { CStr::from_ptr(message) }.to_string_lossy();
                return Err(error(format!("{reason} ({code})")));
            }
        }
        Err(error(format!("result {code}")))
    }
}

fn path_text(path: &Path) -> Result<CString> {
    CString::new(path.to_str().ok_or_else(|| error("non-UTF8 path"))?).map_err(error)
}

fn read_json(buf: Owned) -> Result<Value> {
    // SAFETY: the successful CORE JSON call returns a NUL-terminated UTF-8 string.
    let bytes = unsafe { CStr::from_ptr(buf.0.cast()) }.to_bytes();
    if bytes.len() > MAX_TEXT_BYTES {
        return Err(error("metadata or query too large"));
    }
    serde_json::from_slice(bytes).map_err(error)
}

impl Core {
    fn load(root: &Path) -> Result<Self> {
        let mut files = Vec::new();
        for entry in std::fs::read_dir(root).map_err(error)? {
            let entry = entry.map_err(error)?;
            if entry.file_type().map_err(error)?.is_file()
                && entry
                    .path()
                    .extension()
                    .is_some_and(|s| s.eq_ignore_ascii_case("vvm"))
            {
                files.push(entry.path());
            }
        }
        if files.is_empty() {
            return Err(error("no VVM models installed"));
        }
        files.sort();
        let dict = path_text(&root.join("open_jtalk_dic"))?;
        // SAFETY: fixed APK soname and signatures from voicevox_core.h 0.16.4.
        // The runtime is process-global. Keep the library loaded across retries.
        unsafe {
            if LIB.get().is_none() {
                let _ = LIB.set(Library::new("libvoicevox_core.so").map_err(error)?);
            }
            let lib = LIB.get().unwrap();
            let version = api!(lib,"get_version",()->Text);
            if CStr::from_ptr(version()).to_bytes() != b"0.16.4" {
                return Err(error("expected version 0.16.4"));
            }
            let options = api!(lib,"make_default_load_onnxruntime_options",()->RuntimeOptions);
            let mut rt = null_mut();
            check(
                api!(lib,"onnxruntime_load_once",(RuntimeOptions,*mut Handle)->Code)(
                    options(),
                    &mut rt,
                ),
            )?;
            let mut jt = null_mut();
            let delete = api!(lib,"open_jtalk_rc_delete",(Handle)->());
            check(api!(lib,"open_jtalk_rc_new",(Text,*mut Handle)->Code)(
                dict.as_ptr(),
                &mut jt,
            ))?;
            let jt = Owned(jt, delete);
            let mut synth = null_mut();
            let delete = api!(lib,"synthesizer_delete",(Handle)->());
            check(
                api!(lib,"synthesizer_new",(Handle,Handle,Options,*mut Handle)->Code)(
                    rt,
                    jt.0,
                    Options {
                        acceleration: 1,
                        threads: 2,
                    },
                    &mut synth,
                ),
            )?;
            let synth = Owned(synth, delete);
            let delete = api!(lib,"voice_model_file_delete",(Handle)->());
            for file in files {
                let path = path_text(&file)?;
                let mut model = null_mut();
                check(api!(lib,"voice_model_file_open",(Text,*mut Handle)->Code)(
                    path.as_ptr(),
                    &mut model,
                ))?;
                let model = Owned(model, delete);
                check(
                    api!(lib,"synthesizer_load_voice_model",(Handle,Handle)->Code)(
                        synth.0, model.0,
                    ),
                )?;
            }
            let free = api!(lib,"json_free",(Handle)->());
            let metas = read_json(Owned(
                api!(lib,"synthesizer_create_metas_json",(Handle)->Handle)(synth.0),
                free,
            ))?;
            Ok(Self { lib, synth, metas })
        }
    }
}

/// Validate a staged user folder and publish it only after every model loads.
/// The caller checks both singing roles before the folder is made visible.
pub fn install_voicevox_core_models(
    folder: &Path,
    replace: bool,
    validate: impl FnOnce(&Value) -> std::result::Result<(), String>,
) -> Result<()> {
    update_models(folder, replace, false, None, validate)
}

/// Add staged models or remove one file without disturbing the other installed resources.
pub fn amend_voicevox_core_models(
    folder: &Path,
    remove: Option<&str>,
    validate: impl FnOnce(&Value) -> std::result::Result<(), String>,
) -> Result<()> {
    update_models(folder, voicevox_core_installed(), true, remove, validate)
}

fn update_models(
    folder: &Path,
    replace: bool,
    retain: bool,
    remove: Option<&str>,
    validate: impl FnOnce(&Value) -> std::result::Result<(), String>,
) -> Result<()> {
    let root = ROOT.get().ok_or_else(|| error("no model directory"))?;
    let _exclusive = RENDER
        .try_write()
        .map_err(|_| error("synthesis in progress"))?;
    let mut slot = CORE.lock().map_err(error)?;
    if root.try_exists().map_err(error)? != replace {
        return Err(error("model library changed, reopen the voice menu"));
    }
    // An unloaded library without its dictionary cannot validate a candidate.
    // Only a single existing VVM may be unlinked. Never publish staged files here.
    if retain
        && replace
        && slot.is_none()
        && let Some(name) = remove
        && crate::model_merge::remove_if_incomplete(root, name).map_err(error)?
    {
        GENERATION.fetch_add(1, std::sync::atomic::Ordering::Release);
        return Ok(());
    }
    if retain && replace {
        crate::model_merge::retain_files(root, folder, remove).map_err(error)?;
    }
    let core = Core::load(folder)?;
    validate(&core.metas).map_err(error)?;
    // The picker owns a temporary parent and removes the old set on drop.
    // Never fall back to deleting a working installation before publication.
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    let flags = if replace {
        RenameFlags::EXCHANGE
    } else {
        RenameFlags::NOREPLACE
    };
    renameat_with(CWD, folder, CWD, root, flags).map_err(error)?;
    *slot = Some(core);
    GENERATION.fetch_add(1, std::sync::atomic::Ordering::Release);
    Ok(())
}

/// Detach the installed set atomically, leaving project audio and manifests intact.
pub fn remove_voicevox_core_models() -> Result<()> {
    let root = ROOT.get().ok_or_else(|| error("no model directory"))?;
    let _exclusive = RENDER
        .try_write()
        .map_err(|_| error("synthesis in progress"))?;
    let mut slot = CORE.lock().map_err(error)?;
    let trash = tempfile::tempdir_in(
        root.parent()
            .ok_or_else(|| error("invalid model directory"))?,
    )
    .map_err(error)?;
    std::fs::rename(root, trash.path().join("models")).map_err(error)?;
    *slot = None;
    GENERATION.fetch_add(1, std::sync::atomic::Ordering::Release);
    trash.close().map_err(error)
}

fn with_core<T>(f: impl FnOnce(&Core) -> Result<T>) -> Result<T> {
    let mut slot = CORE.lock().map_err(error)?;
    if slot.is_none() {
        *slot = Some(Core::load(
            ROOT.get().ok_or_else(|| error("no model directory"))?,
        )?);
    }
    f(slot.as_ref().unwrap())
}

/// Return installed CORE character metadata. Loads models on the calling worker.
pub fn voicevox_core_metas() -> Result<Value> {
    with_core(|c| Ok(c.metas.clone()))
}

/// Read a character resource against the same model set as the metadata.
/// The callback must not call CORE again while the installation lock is held.
pub fn with_voicevox_core_resources<T>(read: impl FnOnce(&Value, &Path) -> T) -> Result<T> {
    with_core(|core| {
        let root = ROOT.get().ok_or_else(|| error("no model directory"))?;
        Ok(read(&core.metas, root))
    })
}

fn encode(value: &Value) -> Result<CString> {
    CString::new(serde_json::to_vec(value).map_err(error)?).map_err(error)
}

pub(super) fn predict(endpoint: &str, style: u32, body: Value) -> Result<Value> {
    with_core(|c| {
        let lib = c.lib;
        let mut out = null_mut();
        // SAFETY: input C strings are live until return, out is owned on success.
        unsafe {
            let free = api!(lib,"json_free",(Handle)->());
            if endpoint == "/sing_frame_audio_query" {
                let score = encode(&body)?;
                check(
                    api!(lib,"synthesizer_create_sing_frame_audio_query",(Handle,Text,u32,*mut Handle)->Code)(
                        c.synth.0,
                        score.as_ptr(),
                        style,
                        &mut out,
                    ),
                )?;
            } else {
                let predict = match endpoint {
                    "/sing_frame_f0" => {
                        api!(lib,"synthesizer_create_sing_frame_f0",(Handle,Text,Text,u32,*mut Handle)->Code)
                    }
                    "/sing_frame_volume" => {
                        api!(lib,"synthesizer_create_sing_frame_volume",(Handle,Text,Text,u32,*mut Handle)->Code)
                    }
                    _ => return Err(error("unknown prediction operation")),
                };
                let score = encode(&body["score"])?;
                let query = encode(&body["frame_audio_query"])?;
                check(predict(
                    c.synth.0,
                    score.as_ptr(),
                    query.as_ptr(),
                    style,
                    &mut out,
                ))?;
            }
            read_json(Owned(out, free))
        }
    })
}

pub(super) fn render(style: u32, query: Value, limit: usize) -> Result<Vec<u8>> {
    with_core(|c| {
        let input = encode(&query)?;
        let mut out = null_mut();
        let mut len = 0;
        // SAFETY: CORE returns a contiguous WAV of len bytes, freed after copying.
        unsafe {
            let free = api!(c.lib,"wav_free",(Handle)->());
            check(
                api!(c.lib,"synthesizer_frame_synthesis",(Handle,Text,u32,*mut usize,*mut Handle)->Code)(
                    c.synth.0,
                    input.as_ptr(),
                    style,
                    &mut len,
                    &mut out,
                ),
            )?;
            let wav = Owned(out, free);
            if len > limit || len == 0 {
                return Err(error("invalid WAV size"));
            }
            Ok(std::slice::from_raw_parts(wav.0.cast::<u8>(), len).to_vec())
        }
    })
}
