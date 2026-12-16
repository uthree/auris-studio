//! The ARM CPU topology probe in ONNX Runtime 1.31 can crash during global
//! initialization under Android's x86 native bridge, before android_main.
//! Return the probe's normal unavailable result only on translated builds.
//! No logging, JNI, allocation or Android activity is available at this point.

fn translated(abi: &[u8]) -> bool {
    matches!(abi, b"x86_64" | b"x86")
}

#[cfg(all(target_os = "android", target_arch = "aarch64"))]
#[unsafe(no_mangle)]
extern "C" fn __wrap_cpuinfo_initialize() -> bool {
    use std::ffi::c_char;
    unsafe extern "C" {
        fn __system_property_get(name: *const c_char, value: *mut c_char) -> i32;
        fn __real_cpuinfo_initialize() -> bool;
    }
    // Bionic requires a writable PROP_VALUE_MAX (92 bytes) and a terminated name.
    let mut abi = [0u8; 92];
    let len =
        unsafe { __system_property_get(c"ro.product.cpu.abi".as_ptr(), abi.as_mut_ptr().cast()) };
    if len > 0 && abi.get(..len as usize).is_some_and(translated) {
        return false;
    }
    // The linker resolves __real_ to the original C function with this signature.
    unsafe { __real_cpuinfo_initialize() }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_and_unknown_devices_keep_the_runtime_cpu_probe() {
        assert!(translated(b"x86_64"));
        assert!(translated(b"x86"));
        assert!(!translated(b"arm64-v8a"));
        assert!(!translated(b""));
        assert!(!translated(b"unknown"));
    }
}
