//! APK worker for isolated instrument measurement and plugin discovery.

#[cfg(all(target_os = "android", target_arch = "aarch64"))]
#[path = "../android_cpu.rs"]
mod android_cpu;

#[cfg(target_os = "android")]
fn main() {
    let status = auris_session::handle_drum_probe_worker()
        .or_else(auris_session::handle_plugin_discovery_worker)
        .unwrap_or(2);
    std::process::exit(status);
}

#[cfg(not(target_os = "android"))]
fn main() {
    std::process::exit(2);
}
