//! The one ONNX Runtime environment in the process.
//!
//! Since 2.0.0-rc.14, `ort` builds every session under an explicit [`ort::environment::Environment`], and
//! [`ort::init`] succeeds only once per process: a second build is refused even after the first
//! environment has been dropped. Every crate that opens a session — today `auris-singer`, for its
//! voice models — therefore takes the environment from here rather than building its own, so a
//! second user cannot break the first.
//!
//! The environment is built on first use rather than at start-up, so a session that never loads
//! a model never loads the runtime. It is kept in a static that is never dropped: tearing ONNX
//! Runtime down while the process exits is what `ort` warns against, and a value that is never
//! dropped is never torn down.
#![warn(missing_docs)]

use std::sync::Mutex;

static ENVIRONMENT: Mutex<Option<ort::environment::Environment>> = Mutex::new(None);

/// Failure to prepare the process's inference environment.
#[derive(Debug, thiserror::Error)]
pub enum EnvironmentError {
    /// ONNX Runtime refused to build the environment.
    #[error(transparent)]
    Build(#[from] ort::Error),
    /// The requested shared library could not be loaded.
    #[cfg(all(target_os = "android", target_arch = "x86_64"))]
    #[error(transparent)]
    Load(#[from] ort::LoadDynamicError),
}

/// The process's ONNX Runtime environment, built the first time anything asks for it.
///
/// A failed build is not remembered, so a later call tries again — the runtime library may have
/// been missing the first time and present the next.
///
/// # Errors
///
/// Whatever ONNX Runtime reports when it cannot create the environment.
pub fn environment() -> Result<ort::environment::Environment, EnvironmentError> {
    let mut slot = ENVIRONMENT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(environment) = slot.as_ref() {
        return Ok(environment.clone());
    }
    #[cfg(all(target_os = "android", target_arch = "x86_64"))]
    let builder = ort::init_from(
        std::env::var_os("ORT_DYLIB_PATH")
            .filter(|path| !path.is_empty())
            .unwrap_or_else(|| "libonnxruntime.so".into()),
    )?;
    #[cfg(not(all(target_os = "android", target_arch = "x86_64")))]
    let builder = ort::init();
    let environment = builder.with_name("auris").build()?;
    *slot = Some(environment.clone());
    Ok(environment)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_environment_is_built_once_and_handed_out_again() {
        environment().expect("the runtime builds an environment");
        environment().expect("a second caller reuses it instead of building again");
        assert!(
            ort::init().build().is_err(),
            "ort refuses a second environment, which is why this crate exists"
        );
    }
}
