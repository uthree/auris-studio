//! Exact, native-unit parameter automation shared by live and saved agents.

use crate::{ParamTarget, Session, prelude::*};
use auris_core::automation::{AutomationCurve, AutomationPoint};
use serde::{Deserialize, Serialize};

/// One stable parameter address, independent of names and effect positions.
#[derive(Debug, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ControlTarget {
    /// Track gain in decibels.
    TrackGain {
        /// Stable track ID.
        track: u64,
    },
    /// Track pan in normalized native units.
    TrackPan {
        /// Stable track ID.
        track: u64,
    },
    /// Master gain in decibels.
    MasterGain,
    /// Master pan in normalized native units.
    MasterPan,
    /// The level of one of a track's outputs, in decibels.
    Output {
        /// Stable source track node from mixer_graph, such as track:12.
        source: String,
        /// Stable destination bus node or track:master.
        target: String,
        /// Which output: true for the one taken before the fader. Default false.
        #[serde(default)]
        pre_fader: bool,
    },
    /// Instrument parameter discovered with inspect_instrument.
    Instrument {
        /// Stable instrument track ID.
        track: u64,
        /// Exact descriptor key.
        param: String,
    },
    /// Effect parameter discovered with mixer_graph parameters.
    Effect {
        /// Stable effect node ID.
        node: String,
        /// Exact descriptor key.
        param: String,
    },
}

/// Native automation interpolation.
#[derive(Debug, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Interpolation {
    /// Linear ramps between points.
    Linear,
    /// Hold values until the next point; required for discrete controls.
    Hold,
}

/// A parameter value at an exact absolute timeline tick.
#[derive(Debug, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Point {
    /// Absolute nonnegative timeline tick.
    pub at_tick: i64,
    /// Value in the descriptor's native units.
    pub value: f32,
}

/// Read or atomically revise one parameter lane.
#[derive(Debug, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Operation {
    /// Sample a ramp, periodic wave or seeded walk on an unoccupied span.
    Generate {
        /// Tick window and native value endpoints.
        shape: super::curve_generator::Generator,
    },
    /// Read descriptor, static value, interpolation, points and choice labels.
    Read {
        /// Zero-based point page offset.
        #[serde(default)]
        offset: usize,
        /// Zero-based choice-label page offset.
        #[serde(default)]
        choice_offset: usize,
    },
    /// Merge or replace exact positioned values as one Undo step.
    Set {
        /// 1..4096 unique positions; values use descriptor units.
        points: Vec<Point>,
        /// Replace the entire lane instead of merging supplied positions.
        #[serde(default)]
        replace: bool,
        /// Optional interpolation; omitted preserves the existing/default shape.
        curve: Option<Interpolation>,
    },
    /// Apply a local relative dB change to track_gain with linear ramps.
    /// Reads the underlying level at all four positions. Existing points
    /// inside the span and hold curves are protected.
    GainRide {
        /// First unmodified tick of the attack ramp.
        start_tick: i64,
        /// First tick at the full offset.
        full_tick: i64,
        /// Last tick at the full offset.
        release_tick: i64,
        /// Return to the underlying gain at this tick.
        end_tick: i64,
        /// Signed gain offset in decibels. Negative values lower the track.
        offset_db: f32,
    },
    /// Clear this one lane, preserving the static value.
    Clear,
}

impl Operation {
    /// Whether this operation only reads the document.
    pub fn is_read_only(&self) -> bool {
        matches!(self, Self::Read { .. })
    }
}

impl Session {
    pub(crate) fn agent_control_target(
        &mut self,
        target: &ControlTarget,
    ) -> Result<ParamTarget, String> {
        let track_exists = |id| {
            self.project()
                .track(TrackId(id))
                .map(|_| TrackId(id))
                .ok_or("Unknown track ID")
        };
        match target {
            ControlTarget::TrackGain { track } => Ok(ParamTarget::TrackGain(track_exists(*track)?)),
            ControlTarget::TrackPan { track } => Ok(ParamTarget::TrackPan(track_exists(*track)?)),
            ControlTarget::MasterGain => Ok(ParamTarget::MasterGain),
            ControlTarget::MasterPan => Ok(ParamTarget::MasterPan),
            ControlTarget::Output {
                source,
                target,
                pre_fader,
            } => {
                let track = match self.graph_node(source)? {
                    crate::mixer_graph::MixerNode(Some(track)) => track,
                    _ => return Err("source must be a track node from mixer_graph".into()),
                };
                let to = crate::mixer_graph::destination(self.graph_node(target)?.0);
                let tap = if *pre_fader {
                    auris_core::Tap::PreFader
                } else {
                    auris_core::Tap::PostFader
                };
                self.project()
                    .track(track)
                    .is_some_and(|entry| entry.outputs.iter().any(|o| o.key() == (to, tap)))
                    .then_some(ParamTarget::Output { track, to, tap })
                    .ok_or("Unknown output; mixer_graph read again".into())
            }
            ControlTarget::Instrument { track, param } => {
                let track = track_exists(*track)?;
                let descriptor = self
                    .instrument_descriptors(track)
                    .iter()
                    .find(|d| d.key.as_ref() == param)
                    .cloned()
                    .ok_or("Unknown instrument parameter key; read inspect_instrument")?;
                Ok(ParamTarget::Instrument {
                    track,
                    param: descriptor.id,
                })
            }
            ControlTarget::Effect { node, param } => {
                let (track, slot) = self.graph_effect(node)?;
                let descriptor = self
                    .effect_descriptors(slot)
                    .iter()
                    .find(|d| d.key.as_ref() == param)
                    .cloned()
                    .ok_or("Unknown effect parameter key; read mixer_graph parameters")?;
                Ok(ParamTarget::Effect {
                    track,
                    slot,
                    param: descriptor.id,
                })
            }
        }
    }

    /// Read or edit one native-unit automation lane with revision-checked writes.
    pub fn agent_automation(
        &mut self,
        target: ControlTarget,
        operation: Operation,
        expected_revision: Option<String>,
    ) -> Result<String, String> {
        let target = self.agent_control_target(&target)?;
        let descriptor = self
            .descriptor_for(target)
            .ok_or("Parameter is unavailable")?;
        if let Operation::Read {
            offset,
            choice_offset,
        } = operation
        {
            let lane = self.automation().lane(target);
            let points = lane.map(|lane| lane.points()).unwrap_or_default();
            if offset > points.len() || choice_offset > descriptor.choices.len() {
                return Err("Offset exceeds points or choices".into());
            }
            let page: Vec<_> = points
                .iter()
                .skip(offset)
                .take(128)
                .map(|point| serde_json::json!({"at_tick":point.tick.raw(),"value":point.value}))
                .collect();
            let choices: Vec<_> = descriptor
                .choices
                .iter()
                .skip(choice_offset)
                .take(128)
                .collect();
            let next = offset + page.len();
            let choice_next = choice_offset + choices.len();
            let mut report = self.agent_parameter_report(target, &descriptor);
            report["revision"] = self.agent_document_revision()?.into();
            report["curve"] = serde_json::json!(lane.map(|lane| lane.curve));
            report["points"] = serde_json::json!(page);
            report["total"] = points.len().into();
            report["next_offset"] = serde_json::json!((next < points.len()).then_some(next));
            report["choices"] = serde_json::json!(choices);
            report["next_choice_offset"] =
                serde_json::json!((choice_next < descriptor.choices.len()).then_some(choice_next));
            return Ok(report.to_string());
        }
        if descriptor.read_only && !matches!(operation, Operation::Clear) {
            return Err("parameter is read-only".into());
        }
        if expected_revision.as_deref() != Some(self.agent_document_revision()?.as_str()) {
            return Err("Read automation first and supply its current revision".into());
        }
        match operation {
            Operation::Generate { shape } => {
                let lane = self.automation().lane(target);
                if lane.is_some_and(|l| {
                    l.curve == AutomationCurve::Hold
                        || l.points()
                            .iter()
                            .any(|p| (shape.start_tick..=shape.end_tick).contains(&p.tick.raw()))
                }) {
                    return Err("Choose a free span on a linear lane".into());
                }
                let base = self.param_value(target, &descriptor);
                let points: Vec<_> = shape
                    .sample(
                        Ticks::QUARTER.raw() * 1_000_000,
                        (descriptor.min, descriptor.max),
                        |tick| lane.map_or(base, |l| l.value_at(Ticks(tick))),
                    )?
                    .into_iter()
                    .map(|(tick, value)| AutomationPoint::new(Ticks(tick), value))
                    .collect();
                self.write_automation_points(target, &points, false, Some(AutomationCurve::Linear))
                    .map_err(|e| e.to_string())?;
            }
            Operation::GainRide {
                start_tick,
                full_tick,
                release_tick,
                end_tick,
                offset_db,
            } => {
                if !matches!(target, ParamTarget::TrackGain(_)) {
                    return Err("gain_ride requires track_gain".into());
                }
                let ticks = [start_tick, full_tick, release_tick, end_tick].map(Ticks);
                if start_tick < 0
                    || !ticks.windows(2).all(|pair| pair[0] < pair[1])
                    || !offset_db.is_finite()
                    || offset_db == 0.0
                {
                    return Err("Supply four strictly increasing nonnegative ticks and a finite nonzero offset_db".into());
                }
                let lane = self.automation().lane(target);
                if lane.is_some_and(|lane| {
                    lane.curve == AutomationCurve::Hold
                        || lane
                            .points()
                            .iter()
                            .any(|p| ticks[0] < p.tick && p.tick < ticks[3])
                }) {
                    return Err("Existing hold curve or interior points. Read the lane and choose a free span".into());
                }
                let base = self.param_value(target, &descriptor);
                let points = ticks.map(|tick| {
                    let level = lane.map_or(base, |lane| lane.value_at(tick));
                    let offset = if tick == ticks[1] || tick == ticks[2] {
                        offset_db
                    } else {
                        0.0
                    };
                    AutomationPoint::new(tick, level + offset)
                });
                self.write_automation_points(target, &points, false, Some(AutomationCurve::Linear))
                    .map_err(|e| e.to_string())?;
            }
            Operation::Clear => {
                self.clear_automation(target);
            }
            Operation::Set {
                points,
                replace,
                curve,
            } => {
                if points.is_empty() || points.len() > 4096 {
                    return Err("Supply 1..4096 automation points".into());
                }
                let points = points
                    .into_iter()
                    .map(|point| {
                        if !point.value.is_finite()
                            || (descriptor.clamp(point.value) - point.value).abs() > 1e-5
                        {
                            return Err(
                                "Values must match native bounds and discrete choices".to_string()
                            );
                        }
                        Ok(AutomationPoint {
                            tick: Ticks(point.at_tick),
                            value: point.value,
                        })
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let curve = curve.map(|curve| match curve {
                    Interpolation::Linear => AutomationCurve::Linear,
                    Interpolation::Hold => AutomationCurve::Hold,
                });
                self.write_automation_points(target, &points, replace, curve)
                    .map_err(|e| e.to_string())?;
            }
            Operation::Read { .. } => unreachable!(),
        }
        Ok(serde_json::json!({"revision":self.agent_document_revision()?,"automated":self.is_automated(target)}).to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_automation_pins_and_protects_a_span() {
        let mut s = Session::new(crate::SessionOptions::headless()).unwrap();
        let track = s.add_default_instrument_track("Lead").unwrap();
        let before = s.project().clone();
        let addr = || ControlTarget::TrackPan { track: track.0 };
        let op = || {
            serde_json::from_str(r#"{"kind":"generate","shape":{"start_tick":10,"end_tick":970,"from":-1,"to":1,"wave":"ramp"}}"#).unwrap()
        };
        let rev = s.agent_document_revision().unwrap();
        s.agent_automation(addr(), op(), Some(rev.clone())).unwrap();
        let target = ParamTarget::TrackPan(track);
        assert_eq!(s.automated_value(target, Ticks(490)), Some(0.));
        assert_eq!(s.automated_value(target, Ticks(970)), Some(1.));
        assert_eq!(s.automated_value(target, Ticks(971)), Some(0.));
        assert!(s.agent_automation(addr(), op(), Some(rev)).is_err());
        let rev = s.agent_document_revision().unwrap();
        assert!(s.agent_automation(addr(), op(), Some(rev)).is_err());
        s.undo().unwrap();
        assert_eq!(&before, s.project());
    }
    #[test]
    fn local_gain_ride_follows_the_existing_slope_and_undoes_in_one_step() {
        let mut s = Session::new(crate::SessionOptions::headless()).unwrap();
        let track = s.add_default_instrument_track("Guitar").unwrap();
        let target = ParamTarget::TrackGain(track);
        let addr = || ControlTarget::TrackGain { track: track.0 };
        let ride = || Operation::GainRide {
            start_tick: 200,
            full_tick: 300,
            release_tick: 400,
            end_tick: 500,
            offset_db: -3.0,
        };
        s.write_automation_points(
            target,
            &[
                AutomationPoint::new(Ticks(0), -10.0),
                AutomationPoint::new(Ticks(1000), 0.0),
            ],
            false,
            Some(AutomationCurve::Linear),
        )
        .unwrap();
        let before = s.project().clone();
        let revision = s.agent_document_revision().unwrap();
        s.agent_automation(addr(), ride(), Some(revision.clone()))
            .unwrap();
        let lane = s.automation().lane(target).unwrap();
        for (tick, db) in [
            (100, -9.0),
            (200, -8.0),
            (300, -10.0),
            (400, -9.0),
            (500, -5.0),
            (800, -2.0),
        ] {
            assert!((lane.value_at(Ticks(tick)) - db).abs() < 0.001);
        }
        assert!(s.agent_automation(addr(), ride(), Some(revision)).is_err());
        let current = s.agent_document_revision().unwrap();
        assert!(
            s.agent_automation(addr(), ride(), Some(current.clone()))
                .is_err()
        );
        assert_eq!(current, s.agent_document_revision().unwrap());
        s.undo();
        assert_eq!(s.project(), &before);
    }

    #[test]
    fn a_gain_ride_preserves_static_gain_and_rejects_invalid_writes() {
        let mut s = Session::new(crate::SessionOptions::headless()).unwrap();
        let track = s.add_default_instrument_track("Lead").unwrap();
        let target = ParamTarget::TrackGain(track);
        let addr = || ControlTarget::TrackGain { track: track.0 };
        let ride = |full_tick, offset_db| Operation::GainRide {
            start_tick: 100,
            full_tick,
            release_tick: 300,
            end_tick: 400,
            offset_db,
        };
        let revision = Some(s.agent_document_revision().unwrap());
        assert!(
            s.agent_automation(addr(), ride(100, -2.0), revision.clone())
                .is_err()
        );
        assert!(
            s.agent_automation(addr(), ride(200, 999.0), revision.clone())
                .is_err()
        );
        assert!(
            s.agent_automation(
                ControlTarget::TrackPan { track: track.0 },
                ride(200, -2.0),
                revision.clone()
            )
            .is_err()
        );
        assert!(!s.is_automated(target));
        let base = s.project().track(track).unwrap().mixer.gain_db;
        s.agent_automation(addr(), ride(200, -2.0), revision)
            .unwrap();
        let lane = s.automation().lane(target).unwrap();
        assert_eq!(lane.value_at(Ticks(0)), base);
        assert_eq!(lane.value_at(Ticks(250)), base - 2.0);
        assert_eq!(lane.value_at(Ticks(500)), base);
        assert_eq!(s.project().track(track).unwrap().mixer.gain_db, base);
    }

    #[test]
    fn native_gain_points_round_trip_atomically_and_preserve_static_values() {
        let mut session = Session::new(crate::SessionOptions::headless()).unwrap();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let target = || ControlTarget::TrackGain { track: track.0 };
        let before = session.project().clone();
        let revision = session.agent_document_revision().unwrap();
        session
            .agent_automation(
                target(),
                Operation::Set {
                    points: vec![
                        Point {
                            at_tick: 13,
                            value: -12.0,
                        },
                        Point {
                            at_tick: 997,
                            value: -6.0,
                        },
                    ],
                    replace: true,
                    curve: Some(Interpolation::Linear),
                },
                Some(revision.clone()),
            )
            .unwrap();
        let report: serde_json::Value = serde_json::from_str(
            &session
                .agent_automation(
                    target(),
                    Operation::Read {
                        offset: 0,
                        choice_offset: 0,
                    },
                    None,
                )
                .unwrap(),
        )
        .unwrap();
        assert_eq!(report["points"][0]["at_tick"], 13);
        assert_eq!(report["points"][1]["value"], -6.0);
        assert_eq!(
            session.project().track(track).unwrap().mixer.gain_db,
            before.track(track).unwrap().mixer.gain_db
        );
        let after = session.project().clone();
        assert!(
            session
                .agent_automation(target(), Operation::Clear, Some(revision))
                .is_err()
        );
        assert_eq!(session.project(), &after);
        session.undo();
        assert_eq!(session.project(), &before);
        let revision = session.agent_document_revision().unwrap();
        assert!(
            session
                .agent_automation(
                    target(),
                    Operation::Set {
                        points: vec![
                            Point {
                                at_tick: 0,
                                value: -12.0
                            },
                            Point {
                                at_tick: 997,
                                value: 900.0
                            }
                        ],
                        replace: true,
                        curve: None
                    },
                    Some(revision)
                )
                .is_err()
        );
        assert_eq!(session.project(), &before);
    }
}
