//! Android links the same static ONNX Runtime into the editor and its worker.
fn main() {
    if std::env::var("TARGET").as_deref() == Ok("aarch64-linux-android") {
        println!("cargo:rustc-link-arg=-Wl,--wrap=cpuinfo_initialize");
    }
}
