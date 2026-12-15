//! Candidate wall time, with overlapping tool calls counted once in the overall breakdown.

use auris_session::workshop::{ProductionTiming, ToolUsage};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

#[derive(Clone)]
struct ActiveCall {
    tool: String,
    since: Instant,
}

/// The portion of a candidate's timing still in progress, for a live display.
#[derive(Clone)]
pub struct LiveTiming {
    since: Instant,
    waiting_for_model: bool,
    calls: BTreeMap<String, ActiveCall>,
}

fn micros(duration: Duration) -> u64 {
    duration.as_micros().min(u64::MAX as u128) as u64
}

impl LiveTiming {
    pub(super) fn new(now: Instant) -> Self {
        Self {
            since: now,
            waiting_for_model: false,
            calls: BTreeMap::new(),
        }
    }

    /// Include the unfinished interval in a copy of the persisted totals.
    pub fn breakdown(&self, mut recorded: ProductionTiming, now: Instant) -> ProductionTiming {
        let elapsed = micros(now.saturating_duration_since(self.since));
        recorded.elapsed_us = recorded.elapsed_us.saturating_add(elapsed);
        if !self.calls.is_empty() {
            recorded.tool_us = recorded.tool_us.saturating_add(elapsed);
        } else if self.waiting_for_model {
            recorded.model_wait_us = recorded.model_wait_us.saturating_add(elapsed);
        }
        recorded
    }

    /// Sum the durations so far of a tool's calls that are still running.
    pub fn pending_tool_us(&self, tool: &str, now: Instant) -> u64 {
        self.calls
            .values()
            .filter(|call| call.tool == tool)
            .map(|call| micros(now.saturating_duration_since(call.since)))
            .fold(0, u64::saturating_add)
    }

    fn record(&mut self, recorded: &mut ProductionTiming, now: Instant) {
        *recorded = self.breakdown(*recorded, now);
        self.since = self.since.max(now);
    }

    pub(super) fn model_wait(
        &mut self,
        recorded: &mut ProductionTiming,
        now: Instant,
        waiting: bool,
    ) {
        self.record(recorded, now);
        self.waiting_for_model = waiting;
    }

    pub(super) fn tool_started(
        &mut self,
        recorded: &mut ProductionTiming,
        now: Instant,
        id: String,
        tool: String,
    ) {
        self.record(recorded, now);
        self.calls.insert(
            id,
            ActiveCall {
                tool,
                since: self.since,
            },
        );
    }

    pub(super) fn tool_finished(
        &mut self,
        recorded: &mut ProductionTiming,
        now: Instant,
        id: &str,
    ) -> u64 {
        self.record(recorded, now);
        self.calls.remove(id).map_or(0, |call| {
            micros(self.since.saturating_duration_since(call.since))
        })
    }

    pub(super) fn end_attempt(
        &mut self,
        recorded: &mut ProductionTiming,
        tools: &mut BTreeMap<String, ToolUsage>,
        now: Instant,
    ) {
        self.model_wait(recorded, now, false);
        for call in std::mem::take(&mut self.calls).into_values() {
            let usage = tools.entry(call.tool).or_default();
            let elapsed = micros(self.since.saturating_duration_since(call.since));
            usage.elapsed_us = usage.elapsed_us.saturating_add(elapsed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timing_counts_parallel_tools_once_and_retains_interrupted_work() {
        let started = Instant::now();
        let at = |seconds| started + Duration::from_secs(seconds);
        let mut timeline = LiveTiming::new(started);
        let mut recorded = ProductionTiming::default();
        timeline.model_wait(&mut recorded, at(1), true);
        timeline.tool_started(&mut recorded, at(3), "first".into(), "normalize_mix".into());
        timeline.tool_started(
            &mut recorded,
            at(4),
            "second".into(),
            "inspect_audio".into(),
        );
        let first = timeline.tool_finished(&mut recorded, at(7), "first");
        assert_eq!(first, 4_000_000);
        assert_eq!(timeline.pending_tool_us("inspect_audio", at(8)), 4_000_000);
        assert_eq!(timeline.breakdown(recorded, at(8)).tool_us, 5_000_000);
        let mut tools = BTreeMap::new();
        timeline.end_attempt(&mut recorded, &mut tools, at(9));
        assert_eq!(tools["inspect_audio"].elapsed_us, 5_000_000);
        timeline.model_wait(&mut recorded, at(11), true);
        timeline.model_wait(&mut recorded, at(14), false);
        timeline.end_attempt(&mut recorded, &mut tools, at(16));
        assert_eq!(recorded.elapsed_us, 16_000_000);
        assert_eq!(recorded.model_wait_us, 5_000_000);
        assert_eq!(recorded.tool_us, 6_000_000);
        assert_eq!(recorded.other_us(), 5_000_000);
    }
}
