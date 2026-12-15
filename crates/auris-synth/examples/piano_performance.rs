//! Render one time-ordered piano performance for tools/eval/piano_performance.py.
//! JSON on stdin, interleaved stereo f32 little-endian PCM on stdout.

use auris_core::{
    AudioBuffer, Instrument, NoteEvent, Parameterized, PrepareContext, ProcessContext,
};
use auris_synth::{Model, Physical};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    error::Error,
    io::{self, Write},
};

#[derive(Deserialize)]
struct Performance {
    frames: u32,
    // Absolute frame, MIDI status (without channel), key or controller, value.
    events: Vec<(u32, u8, u8, u8)>,
    #[serde(default)]
    params: BTreeMap<String, f32>,
}

fn main() -> Result<(), Box<dyn Error>> {
    const RATE: f64 = 48_000.0;
    const BLOCK: usize = 256;
    let score: Performance = serde_json::from_reader(io::stdin().lock())?;
    let mut piano = Physical::new(Model::Piano);
    for (key, value) in score.params {
        if !piano.set_param_by_key(&key, value) {
            return Err(format!("unknown parameter {key}").into());
        }
    }
    piano.prepare(&PrepareContext::new(RATE, BLOCK, 2));
    let mut buffer = AudioBuffer::stereo(BLOCK, RATE);
    let mut out = io::BufWriter::new(io::stdout().lock());
    let mut events = score.events.into_iter().peekable();
    let mut block = Vec::new();
    for start in (0..score.frames).step_by(BLOCK) {
        let count = (score.frames - start).min(BLOCK as u32);
        block.clear();
        while let Some(&(time, status, key, data)) = events.peek() {
            if time >= start + count {
                break;
            }
            let frame = time.checked_sub(start).ok_or("unordered MIDI events")?;
            let value = f32::from(data) / 127.0;
            block.push(match status {
                0x90 if data != 0 => NoteEvent::note_on(frame, key, value),
                0x80 | 0x90 => NoteEvent::NoteOff { frame, key },
                0xb0 => NoteEvent::Controller {
                    frame,
                    number: key,
                    value,
                },
                _ => return Err("unsupported MIDI event".into()),
            });
            events.next();
        }
        piano.process(
            &block,
            &mut buffer,
            &ProcessContext::realtime(RATE, BLOCK, u64::from(start), 120.0, true),
        );
        for i in 0..count as usize {
            for c in 0..2 {
                out.write_all(&buffer.channel(c)[i].to_le_bytes())?;
            }
        }
    }
    out.flush()?;
    Ok(())
}
