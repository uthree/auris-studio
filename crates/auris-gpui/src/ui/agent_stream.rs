//! Progress labels and rolling output estimates for both agent panels.
use auris_i18n::Key;
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum AgentPhase {
    #[default]
    Idle,
    Waiting,
    Prefill,
    Thinking,
    Decode,
    Tool,
}

#[derive(Default)]
pub(crate) struct SpeedMeter {
    samples: VecDeque<(Instant, u64)>,
}

impl SpeedMeter {
    pub(crate) fn record(&mut self, tokens: u64) {
        self.record_at(Instant::now(), tokens);
    }

    fn record_at(&mut self, now: Instant, tokens: u64) {
        self.samples.push_back((now, tokens));
        while self
            .samples
            .front()
            .is_some_and(|(at, _)| now.duration_since(*at) > Duration::from_secs(10))
        {
            self.samples.pop_front();
        }
    }

    pub(crate) fn rate(&self) -> Option<f64> {
        let (first, _) = self.samples.front()?;
        let (last, _) = self.samples.back()?;
        let span = last.duration_since(*first);
        if span < Duration::from_millis(500) {
            return None;
        }
        let tokens: u64 = self.samples.iter().skip(1).map(|(_, tokens)| tokens).sum();
        Some(tokens as f64 / span.as_secs_f64())
    }

    pub(crate) fn reset(&mut self) {
        self.samples.clear();
    }
}

pub(crate) fn stream_token_estimate(text: &str) -> u64 {
    let ascii = text.chars().filter(char::is_ascii).count();
    let non_ascii = text.chars().count().saturating_sub(ascii);
    u64::try_from(ascii.div_ceil(4) + non_ascii)
        .unwrap_or(u64::MAX)
        .max(1)
}

impl AgentPhase {
    pub(crate) fn parse(phase: &str) -> Option<Self> {
        Some(match phase {
            "waiting" => AgentPhase::Waiting,
            "prefill" => AgentPhase::Prefill,
            "thinking" => AgentPhase::Thinking,
            "decode" => AgentPhase::Decode,
            "tool" => AgentPhase::Tool,
            "idle" => AgentPhase::Idle,
            _ => return None,
        })
    }

    pub(crate) fn key(self) -> Key {
        match self {
            AgentPhase::Idle => Key::AgentPhaseIdle,
            AgentPhase::Waiting => Key::AgentPhaseWaiting,
            AgentPhase::Prefill => Key::AgentPhasePrefill,
            AgentPhase::Thinking => Key::AgentPhaseThinking,
            AgentPhase::Decode => Key::AgentPhaseDecode,
            AgentPhase::Tool => Key::AgentPhaseTool,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn phases_and_mixed_script_estimates_are_shared() {
        assert!(AgentPhase::parse("thinking").unwrap().key() == Key::AgentPhaseThinking);
        assert!(AgentPhase::parse("unknown").is_none());
        assert_eq!(stream_token_estimate("abcd曲"), 2);
        let mut speed = SpeedMeter::default();
        speed.record(1);
        assert_eq!(speed.rate(), None);
    }

    #[test]
    fn speed_uses_a_stable_recent_window() {
        let mut speed = SpeedMeter::default();
        let start = Instant::now();
        speed.record_at(start, 50);
        speed.record_at(start + Duration::from_secs(1), 10);
        speed.record_at(start + Duration::from_secs(2), 10);
        assert!((speed.rate().unwrap() - 10.0).abs() < 0.01);
        speed.reset();
        assert_eq!(speed.rate(), None);
    }
}
