//! APK worker for synthesizing isolated drum samples.

#[cfg(target_os = "android")]
fn main() {
    std::process::exit(auris_session::handle_drum_probe_worker().unwrap_or(2));
}

#[cfg(not(target_os = "android"))]
fn main() {
    std::process::exit(2);
}
