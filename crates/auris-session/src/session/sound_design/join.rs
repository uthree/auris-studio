//! Sample-level checks for a cut between two raw audio windows.

use super::{SoundBuffer, check};
use serde::Serialize;
use serde_json::{Value, json};
use std::sync::atomic::AtomicBool;

#[derive(Clone, Copy)]
struct Boundary {
    left: usize,
    right: usize,
}

#[derive(Serialize)]
struct ChannelStep {
    outgoing_sample: f64,
    incoming_sample: f64,
    amplitude_step: f64,
}

fn channel_steps<'a>(
    outgoing: &'a SoundBuffer,
    incoming: &'a SoundBuffer,
    boundary: Boundary,
) -> impl Iterator<Item = ChannelStep> + 'a {
    outgoing
        .audio
        .iter_channels()
        .zip(incoming.audio.iter_channels())
        .map(move |(left, right)| {
            let outgoing_sample = f64::from(left[boundary.left - 1]);
            let incoming_sample = f64::from(right[boundary.right]);
            ChannelStep {
                outgoing_sample,
                incoming_sample,
                amplitude_step: incoming_sample - outgoing_sample,
            }
        })
}

fn peak_step(outgoing: &SoundBuffer, incoming: &SoundBuffer, boundary: Boundary) -> f64 {
    channel_steps(outgoing, incoming, boundary)
        .map(|channel| channel.amplitude_step.abs())
        .fold(0.0, f64::max)
}

fn description(outgoing: &SoundBuffer, incoming: &SoundBuffer, boundary: Boundary) -> Value {
    let channels = channel_steps(outgoing, incoming, boundary).collect::<Vec<_>>();
    let peak = peak_step(outgoing, incoming, boundary);
    json!({
        "outgoing":outgoing.position(boundary.left),"incoming":incoming.position(boundary.right),
        "channels":channels,"max_abs_step":peak
    })
}

fn boundary_frame(
    sound: &SoundBuffer,
    seconds: Option<f64>,
    outgoing: bool,
) -> Result<usize, String> {
    let frames = sound.audio.frame_count();
    let frame = match seconds {
        Some(seconds) if (0.0..=sound.audio.duration_seconds()).contains(&seconds) => {
            (seconds * sound.audio.sample_rate()).round() as usize
        }
        Some(_) => return Err("Use a boundary inside the analyzed audio window".into()),
        None => {
            if outgoing {
                frames
            } else {
                0
            }
        }
    };
    if (outgoing && frame == 0) || (!outgoing && frame >= frames) {
        return Err("The outgoing side needs a sample before its cut, and the incoming side needs one at its cut".into());
    }
    Ok(frame)
}

pub(super) fn inspect(
    outgoing: &SoundBuffer,
    incoming: &SoundBuffer,
    left_seconds: Option<f64>,
    right_seconds: Option<f64>,
    search_ms: u32,
    cancelled: &AtomicBool,
) -> Result<Value, String> {
    let rate = outgoing.audio.sample_rate();
    let channels = outgoing.audio.channel_count();
    if rate != incoming.audio.sample_rate() || channels != incoming.audio.channel_count() {
        return Err(
            "Inspect a join using sources at the same sample rate and channel count".into(),
        );
    }
    if !(8000.0..=192_000.0).contains(&rate)
        || channels > 8
        || [outgoing, incoming].iter().any(|source| {
            source
                .audio
                .iter_channels()
                .flatten()
                .any(|sample| !sample.is_finite())
        })
    {
        return Err(
            "Join inspection needs finite audio at 8–192 kHz with up to eight channels".into(),
        );
    }
    check(cancelled)?;
    let boundary = Boundary {
        left: boundary_frame(outgoing, left_seconds, true)?,
        right: boundary_frame(incoming, right_seconds, false)?,
    };
    let radius = (f64::from(search_ms) * rate / 1000.0).round() as usize;
    let current_peak = peak_step(outgoing, incoming, boundary);
    // Search each edge independently: a suggestion moves only one cut and preserves the other.
    let left = boundary.left.saturating_sub(radius).max(1)
        ..=boundary
            .left
            .saturating_add(radius)
            .min(outgoing.audio.frame_count());
    let right = boundary.right.saturating_sub(radius)
        ..=boundary
            .right
            .saturating_add(radius)
            .min(incoming.audio.frame_count() - 1);
    let mut best = None;
    for candidate in left
        .map(|left| Boundary { left, ..boundary })
        .chain(right.map(|right| Boundary { right, ..boundary }))
    {
        check(cancelled)?;
        let step = peak_step(outgoing, incoming, candidate);
        let moved =
            candidate.left.abs_diff(boundary.left) + candidate.right.abs_diff(boundary.right);
        if step < current_peak
            && best
                .as_ref()
                .is_none_or(|&(best_step, best_moved, _)| (step, moved) < (best_step, best_moved))
        {
            best = Some((step, moved, candidate));
        }
    }
    Ok(json!({
        "sample_rate":rate,"search_ms":search_ms,
        "measured":description(outgoing,incoming,boundary),
        "nearby_join":best.map(|(_,_,candidate)| description(outgoing,incoming,candidate)),
        "interpretation":"The amplitude step is measured per channel at a hard join, before fades and other project processing. The nearby join minimizes the largest channel step by moving one boundary."
    }))
}
