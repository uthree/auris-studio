//! Desktop compatibility with the Android 14 document picker export.
//! Captured from a two-note test clip without a selected voice at 9c947cd5.
use auris_session::Session;

#[test]
fn read_android_export() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/android-singer.frames.json");
    let frames = Session::read_singer_frames(&path).unwrap();
    assert_eq!(frames.len(), 70);
    assert!((frames.hop_seconds - 0.01).abs() < 1e-9);
    assert_eq!(frames.inventory, ["sil", "n", "i", "k", "a"]);
    assert_eq!(&frames.phonemes[7..13], &[1, 1, 1, 2, 2, 2]);
    assert_eq!(&frames.phonemes[63..69], &[3, 3, 3, 4, 4, 4]);
    assert!((frames.f0_hz[7] - 311.127).abs() < 0.001);
    assert!((frames.f0_hz[63] - 349.228).abs() < 0.001);
    assert!(frames.energy[8] > 0.7 && frames.energy[64] > 0.7);
    assert!(frames.energy[13..63].iter().all(|&e| e == 0.0));
}
