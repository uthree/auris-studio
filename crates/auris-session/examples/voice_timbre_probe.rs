//! Sings the voice-map probe for every speaker of a voice and writes each recording as a WAV,
//! with the written note spans beside it, for studying descriptors outside the application.
//!
//! `cargo run -p auris-session --example voice_timbre_probe -- <voice entry> <output dir>`

use std::{error::Error, fs, path::PathBuf};

use auris_session::{Session, SessionOptions};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let voice = std::path::absolute(PathBuf::from(args.next().ok_or("expected a voice entry")?))?;
    let directory = PathBuf::from(args.next().ok_or("expected an output directory")?);
    fs::create_dir_all(&directory)?;
    let mut session = Session::new(SessionOptions::headless())?;
    let probes = session.sing_voice_timbre_probe(&voice, None)?;
    let mut index = Vec::new();
    for probe in &probes {
        let file = format!("{:03}.wav", probe.speaker_index);
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: probe.sample_rate,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut writer = hound::WavWriter::create(directory.join(&file), spec)?;
        for sample in &probe.samples {
            writer.write_sample(*sample)?;
        }
        writer.finalize()?;
        index.push(serde_json::json!({
            "file": file,
            "speaker": probe.speaker,
            "speaker_index": probe.speaker_index,
            "identity": probe.identity,
            "spans": probe.spans.iter().map(|span| serde_json::json!({
                "pitch": span.pitch, "syllable": span.syllable, "from": span.from, "to": span.to,
            })).collect::<Vec<_>>(),
        }));
        println!("{}  {}", probe.speaker_index, probe.speaker);
    }
    fs::write(
        directory.join("probes.json"),
        serde_json::to_string_pretty(&index)?,
    )?;
    Ok(())
}
