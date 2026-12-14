//! Reads probe recordings written by `voice_timbre_probe` back through the voice-map
//! descriptors, and prints each speaker's axes, for checking them against another reading.
//!
//! `cargo run -p auris-session --example voice_timbre_read -- <probe dir>`

use std::{error::Error, fs, path::PathBuf};

use auris_analysis::voice_timbre::VoiceAxes;
use auris_session::voice_timbres::{PROBE_SYLLABLES, ProbeSpan, VoiceProbe};

fn main() -> Result<(), Box<dyn Error>> {
    let directory = PathBuf::from(std::env::args_os().nth(1).ok_or("expected a directory")?);
    let index: Vec<serde_json::Value> =
        serde_json::from_str(&fs::read_to_string(directory.join("probes.json"))?)?;
    let mut rows = Vec::new();
    for entry in index {
        let mut reader = hound::WavReader::open(directory.join(entry["file"].as_str().unwrap()))?;
        let sample_rate = reader.spec().sample_rate;
        let samples: Vec<f32> = reader.samples::<f32>().collect::<Result<_, _>>()?;
        let spans = entry["spans"]
            .as_array()
            .unwrap()
            .iter()
            .map(|span| ProbeSpan {
                pitch: span["pitch"].as_u64().unwrap() as u8,
                syllable: PROBE_SYLLABLES
                    .iter()
                    .find(|s| **s == span["syllable"].as_str().unwrap())
                    .unwrap(),
                from: span["from"].as_f64().unwrap(),
                to: span["to"].as_f64().unwrap(),
            })
            .collect();
        let probe = VoiceProbe {
            speaker_index: entry["speaker_index"].as_u64().unwrap() as u32,
            speaker: entry["speaker"].as_str().unwrap().to_string(),
            identity: String::new(),
            samples,
            sample_rate,
            spans,
        };
        let Some(descriptors) = probe.descriptors() else {
            println!("{}  (nothing to read)", probe.speaker);
            continue;
        };
        let axes = VoiceAxes::from_descriptors(&descriptors);
        println!(
            "{:<30} tilt {:6.1} ap {:.3} scale {:.3}  ->  bright {:+.2} breath {:+.2} depth {:+.2}",
            probe.speaker,
            descriptors.tilt_db,
            descriptors.aperiodicity,
            descriptors.tract_scale,
            axes.brightness,
            axes.breathiness,
            axes.depth
        );
        rows.push(
            serde_json::json!({"speaker": probe.speaker, "features": descriptors.features,
            "tract_scale": descriptors.tract_scale}),
        );
    }
    fs::write(
        directory.join("rust_features.json"),
        serde_json::to_string(&rows)?,
    )?;
    Ok(())
}
