use std::{
    path::{Component, Path, PathBuf},
    sync::{Mutex, mpsc},
};

use gpui_mobile::android::jni as mobile_jni;
use jni::{
    EnvUnowned,
    errors::ThrowRuntimeExAndDefault,
    jni_sig, jni_str,
    objects::{JClass, JString, JValue},
};

pub(super) type PickResult = Result<Option<PathBuf>, String>;

struct PendingPick {
    location: PathBuf,
    exporting: bool,
    sender: mpsc::Sender<PickResult>,
}

static PENDING: Mutex<Option<PendingPick>> = Mutex::new(None);

enum Selection<'a> {
    Import {
        extensions: &'a [&'a str],
        limit: i64,
        max_files: i32,
        large_files: Option<(&'a [&'a str], u64)>,
    },
    Export {
        name: &'a str,
        mime_type: &'a str,
    },
}

#[unsafe(no_mangle)]
extern "system" fn Java_org_auris_studio_gpui_SketchActivity_finishDocumentPick<'local>(
    mut env: EnvUnowned<'local>,
    _class: JClass<'local>,
    location: JString<'local>,
    name: JString<'local>,
    error: JString<'local>,
) {
    env.with_env(|env| -> jni::errors::Result<()> {
        let location = PathBuf::from(location.try_to_string(env)?);
        let name = name.try_to_string(env)?;
        let error = error.try_to_string(env)?;
        let mut pending = PENDING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if pending
            .as_ref()
            .is_some_and(|pick| pick.location == location)
            && let Some(pick) = pending.take()
        {
            let mut components = Path::new(&name).components();
            let basename = matches!(
                (components.next(), components.next()),
                (Some(Component::Normal(_)), None)
            );
            let result = if !error.is_empty() {
                Err(error)
            } else if name.is_empty() {
                Ok(None)
            } else if pick.exporting {
                // Export callers only display this label. Never use it to open the destination.
                Ok(Some(
                    if basename
                        && !name.contains(['/', '\\'])
                        && !name.chars().any(char::is_control)
                    {
                        PathBuf::from(name)
                    } else {
                        location.file_name().map(PathBuf::from).unwrap_or_default()
                    },
                ))
            } else if basename && !name.contains(['/', '\\']) {
                Ok(Some(location.join(name)))
            } else {
                Err("Android returned an invalid file name".into())
            };
            let _ = pick.sender.send(result);
        }
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

pub(super) fn pick_import(
    directory: &Path,
    extensions: &[&str],
    byte_limit: Option<usize>,
) -> Result<mpsc::Receiver<PickResult>, String> {
    request(
        directory,
        Selection::Import {
            extensions,
            limit: byte_limit.map_or(-1, |limit| i64::try_from(limit).unwrap_or(i64::MAX)),
            max_files: 1,
            large_files: None,
        },
    )
}

pub(super) fn pick_samples(
    directory: &Path,
    extensions: &[&str],
) -> Result<mpsc::Receiver<PickResult>, String> {
    request(
        directory,
        Selection::Import {
            extensions,
            limit: -1,
            large_files: None,
            max_files: auris_session::prelude::MAX_SAMPLE_ZONES as i32,
        },
    )
}

pub(super) fn pick_import_with_larger_files(
    directory: &Path,
    extensions: &[&str],
    byte_limit: u64,
    larger_extensions: &[&str],
    larger_limit: u64,
) -> Result<mpsc::Receiver<PickResult>, String> {
    request(
        directory,
        Selection::Import {
            extensions,
            limit: i64::try_from(byte_limit).unwrap_or(i64::MAX),
            max_files: 1,
            large_files: Some((larger_extensions, larger_limit)),
        },
    )
}

pub(super) fn export_file(
    path: &Path,
    name: &str,
    mime_type: &str,
) -> Result<mpsc::Receiver<PickResult>, String> {
    request(path, Selection::Export { name, mime_type })
}

fn request(
    location: &Path,
    selection: Selection<'_>,
) -> Result<mpsc::Receiver<PickResult>, String> {
    let (sender, receiver) = mpsc::channel();
    {
        let mut pending = PENDING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if pending.is_some() {
            return Err("A file picker is already open".into());
        }
        *pending = Some(PendingPick {
            location: location.to_path_buf(),
            exporting: matches!(selection, Selection::Export { .. }),
            sender,
        });
    }
    let result = mobile_jni::with_env(|env| {
        let activity = mobile_jni::activity(env)?;
        let send = |env: &mut jni::Env<'_>| -> jni::errors::Result<()> {
            let path = env.new_string(location.to_string_lossy())?;
            match selection {
                Selection::Import {
                    extensions,
                    limit,
                    large_files,
                    max_files,
                } => {
                    let (larger_extensions, larger_limit) = large_files.unwrap_or((&[], 0));
                    let extensions = env.new_string(extensions.join(","))?;
                    let larger_extensions = env.new_string(larger_extensions.join(","))?;
                    env.call_method(
                        &activity,
                        jni_str!("requestDocumentImport"),
                        jni_sig!("(Ljava/lang/String;Ljava/lang/String;JLjava/lang/String;JI)V"),
                        &[
                            JValue::Object(&path),
                            JValue::Object(&extensions),
                            JValue::Long(limit),
                            JValue::Object(&larger_extensions),
                            JValue::Long(i64::try_from(larger_limit).unwrap_or(i64::MAX)),
                            JValue::Int(max_files),
                        ],
                    )?;
                }
                Selection::Export { name, mime_type } => {
                    let name = env.new_string(name)?;
                    let mime_type = env.new_string(mime_type)?;
                    env.call_method(
                        &activity,
                        jni_str!("requestDocumentExport"),
                        jni_sig!("(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V"),
                        &[
                            JValue::Object(&path),
                            JValue::Object(&name),
                            JValue::Object(&mime_type),
                        ],
                    )?;
                }
            }
            Ok(())
        };
        send(env).map_err(|error| error.to_string())
    });
    if let Err(error) = result {
        PENDING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        return Err(error);
    }
    Ok(receiver)
}
