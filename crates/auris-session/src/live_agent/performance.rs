//! Typed, partial edits and preset application for non-destructive clip/track performance.
mod effects;
#[cfg(test)]
mod tests;
use super::*;
use auris_core::{
    ArpPattern, ArpReset, Arpeggiate, Dynamics, Harmonize, HarmonizeMode, Interpretation,
    NoteRepeat, RepeatCurve, RepeatMinLength, StepRate,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

fn expression(stack: &[NoteTransform], seed: u64) -> Expression {
    stack
        .iter()
        .find_map(|stage| match stage {
            NoteTransform::Expression { settings } => Some(settings.clone()),
            _ => None,
        })
        .unwrap_or(Expression {
            seed,
            ..Default::default()
        })
}

fn interpretation(stack: &[NoteTransform]) -> Interpretation {
    stack
        .iter()
        .find_map(|stage| match stage {
            NoteTransform::Interpretation { settings } => Some(settings.clone()),
            _ => None,
        })
        .unwrap_or_default()
}

fn dynamics(stack: &[NoteTransform]) -> Dynamics {
    stack
        .iter()
        .find_map(|stage| match stage {
            NoteTransform::Dynamics { settings } => Some(settings.clone()),
            _ => None,
        })
        .unwrap_or_default()
}

fn strum(stack: &[NoteTransform]) -> Strum {
    stack
        .iter()
        .find_map(|stage| match stage {
            NoteTransform::Strum { settings } => Some(settings.clone()),
            _ => None,
        })
        .unwrap_or_default()
}

fn ghost(stack: &[NoteTransform], seed: u64) -> GhostNotes {
    stack
        .iter()
        .find_map(|stage| match stage {
            NoteTransform::Ghost { settings } => Some(settings.clone()),
            _ => None,
        })
        .unwrap_or(GhostNotes {
            seed,
            ..Default::default()
        })
}

fn harmonize_settings(stack: &[NoteTransform]) -> Harmonize {
    stack
        .iter()
        .find_map(|stage| match stage {
            NoteTransform::Harmonize { settings } => Some(settings.clone()),
            _ => None,
        })
        .unwrap_or_default()
}

fn arpeggiate_settings(stack: &[NoteTransform], seed: u64) -> Arpeggiate {
    stack
        .iter()
        .find_map(|stage| match stage {
            NoteTransform::Arpeggiate { settings } => Some(settings.clone()),
            _ => None,
        })
        .unwrap_or(Arpeggiate {
            seed,
            ..Default::default()
        })
}

fn note_repeat_settings(stack: &[NoteTransform]) -> NoteRepeat {
    stack
        .iter()
        .find_map(|stage| match stage {
            NoteTransform::NoteRepeat { settings } => Some(settings.clone()),
            _ => None,
        })
        .unwrap_or_default()
}

fn family(stage: &NoteTransform) -> Option<ResetStage> {
    Some(match stage {
        NoteTransform::Swing { .. } => ResetStage::Swing,
        NoteTransform::Gate { .. } => ResetStage::Gate,
        NoteTransform::Interpretation { .. } => ResetStage::Interpretation,
        NoteTransform::Dynamics { .. } => ResetStage::Dynamics,
        NoteTransform::Ghost { .. } => ResetStage::Ghost,
        NoteTransform::Strum { .. } => ResetStage::Strum,
        NoteTransform::Harmonize { .. } => ResetStage::Harmonize,
        NoteTransform::Arpeggiate { .. } => ResetStage::Arpeggiate,
        NoteTransform::NoteRepeat { .. } => ResetStage::NoteRepeat,
        NoteTransform::Expression { .. } => ResetStage::Expression,
        NoteTransform::Legato { .. } => ResetStage::Legato,
        NoteTransform::Pitch { .. } => ResetStage::Pitch,
        NoteTransform::ForDrumVoice { .. } => return None,
    })
}

fn rank(stage: &NoteTransform) -> usize {
    match stage {
        NoteTransform::Harmonize { .. } => 0,
        NoteTransform::Arpeggiate { .. } => 1,
        NoteTransform::NoteRepeat { .. } => 2,
        NoteTransform::Swing { .. } => 3,
        NoteTransform::Gate { .. } => 4,
        NoteTransform::Interpretation { .. } => 5,
        NoteTransform::Dynamics { .. } => 6,
        NoteTransform::Ghost { .. } => 7,
        NoteTransform::Strum { .. } => 8,
        NoteTransform::ForDrumVoice { .. } => 9,
        NoteTransform::Expression { .. } => 10,
        NoteTransform::Legato { .. } => 11,
        NoteTransform::Pitch { .. } => 12,
    }
}

fn replace(stack: &mut Vec<NoteTransform>, kind: ResetStage, replacement: Option<NoteTransform>) {
    let held = stack.iter().position(|stage| family(stage) == Some(kind));
    match (held, replacement) {
        (Some(at), Some(stage)) => stack[at] = stage,
        (Some(at), None) => {
            stack.remove(at);
        }
        (None, Some(stage)) => {
            let at = stack
                .iter()
                .position(|other| rank(other) > rank(&stage))
                .unwrap_or(stack.len());
            stack.insert(at, stage);
        }
        (None, None) => {}
    }
}

fn merge<T: Serialize + serde::de::DeserializeOwned>(
    settings: T,
    patch: &impl Serialize,
) -> Result<T, String> {
    let mut held = serde_json::to_value(settings).map_err(|e| e.to_string())?;
    let updates = serde_json::to_value(patch).map_err(|e| e.to_string())?;
    if let (Some(held), Some(updates)) = (held.as_object_mut(), updates.as_object()) {
        for (key, value) in updates {
            if !value.is_null() && held.contains_key(key) {
                held.insert(key.clone(), value.clone());
            }
        }
    }
    serde_json::from_value(held).map_err(|e| e.to_string())
}

fn has_update(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Null => false,
        serde_json::Value::Object(values) => values.values().any(has_update),
        serde_json::Value::Array(values) => !values.is_empty(),
        _ => true,
    }
}

/// The three shaping amounts the window's shape dial and the agent's `shape` move together.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShapeParts {
    /// The melodic contour's strength, 0 to 1.
    pub contour: f32,
    /// The phrase swell, 0 to 1.
    pub swell: f32,
    /// The signed beat accent, -1 to 1.
    pub accent: f32,
}

impl ShapeParts {
    /// The contour, swell and accent a stack holds.
    pub fn of(stack: &[NoteTransform]) -> ShapeParts {
        let expr = expression(stack, 0);
        let interp = interpretation(stack);
        ShapeParts {
            contour: interp.contour.clamp(0.0, 1.0),
            swell: expr.swell.clamp(0.0, 1.0),
            accent: expr.accent.clamp(-1.0, 1.0),
        }
    }

    /// How shaped the playing is: the strongest of the three.
    pub fn peak(self) -> f32 {
        self.contour
            .max(self.swell)
            .max(self.accent.abs())
            .clamp(0.0, 1.0)
    }

    /// The three at a shape of `fraction`, rounded to whole percent.
    pub fn scaled(self, fraction: f32, line: bool) -> ShapeParts {
        let fraction = fraction.clamp(0.0, 1.0);
        let round = |value: f32| (value * 100.0).round() / 100.0;
        let peak = self.peak();
        let next = if peak > 0.0 {
            let scale = fraction / peak;
            ShapeParts {
                contour: self.contour * scale,
                swell: self.swell * scale,
                accent: self.accent * scale,
            }
        } else if line {
            ShapeParts {
                contour: fraction,
                swell: 0.0,
                accent: 0.0,
            }
        } else {
            ShapeParts {
                contour: 0.0,
                swell: fraction,
                accent: 0.0,
            }
        };
        ShapeParts {
            contour: round(next.contour),
            swell: round(next.swell),
            accent: round(next.accent),
        }
    }
}

/// One target edit for `set_performance`: select one clip, one track, or a list of clips,
/// optionally install a named `preset`, and optionally apply partial `settings` overrides.
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct PerformanceEdit {
    /// Stable MIDI clip ID (omit when targeting track or clips).
    pub clip: Option<u64>,
    /// Stable track ID: applies to every MIDI clip on that track in one Undo step.
    pub track: Option<u64>,
    /// 1..64 MIDI clip IDs to update together in one Undo step.
    #[serde(default)]
    #[schemars(length(max = 64))]
    pub clips: Vec<u64>,
    /// Exact drum writer name within a drum clip; omit for the whole clip.
    pub drum_voice: Option<String>,
    /// Optional preset name to replace the target stack before applying any `settings` overrides.
    pub preset: Option<String>,
    /// Partial performance control edits applied on top of existing stages (or `preset`).
    pub settings: Option<PerformancePatch>,
}

impl Session {
    fn performance_scope(
        &self,
        clip: ClipId,
        voice: Option<&str>,
    ) -> Result<(Vec<NoteTransform>, bool), String> {
        let (track, target) = self
            .project()
            .midi_clip(clip)
            .ok_or("Unknown MIDI clip ID")?;
        let track = self.project().track(track).ok_or("Unknown track ID")?;
        let melodic = track.kind.as_instrument().is_some() && !track.kind.is_drum();
        let Some(voice) = voice else {
            return Ok((target.active_transforms(), melodic));
        };
        if !track.kind.is_drum() || voice.trim().is_empty() {
            return Err("drum_voice requires a drum clip and an exact nonempty writer name".into());
        }
        let scoped = target
            .transforms
            .iter()
            .filter(|slot| slot.enabled)
            .find_map(|slot| match &slot.transform {
                NoteTransform::ForDrumVoice {
                    voice: held,
                    transforms,
                } if held == voice => Some(transforms.clone()),
                _ => None,
            });
        let known = scoped.is_some()
            || target.notes.iter().any(|note| note.drum_voice == voice)
            || target
                .recipe
                .as_ref()
                .is_some_and(|recipe| recipe.drum_voices.iter().any(|part| part.name == voice));
        if !known {
            return Err(
                "Unknown drum writer; use exact drum_voice names from inspect_performance or read_notes"
                    .into(),
            );
        }
        Ok((scoped.unwrap_or_default(), false))
    }

    /// The instrument family of the clip's track, which decides what is offered on it.
    fn performance_family(&self, clip: ClipId) -> PresetFamily {
        self.project()
            .midi_clip(clip)
            .and_then(|(track, _)| self.project().track(track))
            .map_or(PresetFamily::Other, crate::performance_presets::family_hint)
    }

    pub(super) fn agent_inspect_performance(
        &self,
        clip: ClipId,
        voice: Option<&str>,
    ) -> Result<String, String> {
        let (stack, melodic) = self.performance_scope(clip, voice)?;
        let (track_id, target) = self
            .project()
            .midi_clip(clip)
            .ok_or("Unknown MIDI clip ID")?;
        let scalar = |kind: ResetStage| stack.iter().find(|stage| family(stage) == Some(kind));
        let pitch = stack
            .iter()
            .find_map(|s| match s {
                NoteTransform::Pitch { settings } => Some(settings.clone()),
                _ => None,
            })
            .unwrap_or_default();
        let interp = interpretation(&stack);
        let swing = scalar(ResetStage::Swing);
        let voices: std::collections::BTreeSet<_> = target
            .notes
            .iter()
            .filter(|n| !n.drum_voice.is_empty())
            .map(|n| n.drum_voice.as_str())
            .chain(
                target
                    .recipe
                    .iter()
                    .flat_map(|r| r.drum_voices.iter().map(|v| v.name.as_str())),
            )
            .chain(target.transforms.iter().filter_map(|s| match &s.transform {
                NoteTransform::ForDrumVoice { voice, .. } if s.enabled => Some(voice.as_str()),
                _ => None,
            }))
            .collect();
        let note_effects = effects::measure(target, &stack, voice, self.project());
        let pitch_effects = note_effects
            .get("pitch_effects")
            .cloned()
            .unwrap_or_else(|| serde_json::json!([]));
        let suggested_preset = self
            .project()
            .track(track_id)
            .and_then(|t| crate::performance_presets::suggested_preset(t, target));
        Ok(serde_json::json!({
            "clip": clip.0,
            "drum_voice": voice,
            "available_drum_voices": voices.iter().take(64).collect::<Vec<_>>(),
            "drum_voice_count": voices.len(),
            "melodic_pitch_supported": melodic,
            "instrument_family": self.performance_family(clip),
            "suggested_preset": suggested_preset,
            "suited_stages": ResetStage::ALL
                .into_iter()
                .filter(|stage| crate::performance_presets::stage_suits(self.performance_family(clip), *stage))
                .collect::<Vec<_>>(),
            "stage_order": stack.iter().filter_map(family).take(64).collect::<Vec<_>>(),
            "stage_count": stack.len(),
            "note_effects": note_effects,
            "pitch_effects": pitch_effects,
            "units": {
                "ratios": "0..1",
                "swing_percent": "50..75 percent",
                "times": "milliseconds",
                "pitch_depths": "semitones"
            },
            "settings": {
                "humanize": match scalar(ResetStage::Expression) {
                    Some(NoteTransform::Expression { settings }) => settings.timing.max(settings.velocity),
                    _ => 0.0
                },
                "swing_percent": match swing {
                    Some(NoteTransform::Swing { percent, .. }) => *percent,
                    _ => 50
                },
                "swing_grid": match swing {
                    Some(NoteTransform::Swing { subdivision, .. }) => *subdivision,
                    _ => Subdivision::Sixteenth
                },
                "gate": match scalar(ResetStage::Gate) {
                    Some(NoteTransform::Gate { amount }) => *amount,
                    _ => 1.0
                },
                "legato": match scalar(ResetStage::Legato) {
                    Some(NoteTransform::Legato { amount }) => *amount,
                    _ => 0.0
                },
                "shape": ShapeParts::of(&stack).peak(),
                "contour": interp.contour,
                "voicing": interp.voicing,
                "articulation": interp.articulate,
                "register": interp.register,
                "dynamics": scalar(ResetStage::Dynamics).map(|_| dynamics(&stack)),
                "dynamic_mark_count": target.dynamics.len(),
                "expression": scalar(ResetStage::Expression).map(|_| expression(&stack, clip.0)),
                "strum": scalar(ResetStage::Strum).map(|_| strum(&stack)),
                "ghost": scalar(ResetStage::Ghost).map(|_| ghost(&stack, clip.0)),
                "harmonize": scalar(ResetStage::Harmonize).map(|_| harmonize_settings(&stack)),
                "arpeggiate": scalar(ResetStage::Arpeggiate).map(|_| arpeggiate_settings(&stack, clip.0)),
                "note_repeat": scalar(ResetStage::NoteRepeat).map(|_| note_repeat_settings(&stack)),
                "pitch": scalar(ResetStage::Pitch).map(|_| pitch)
            },
            "non_destructive": true
        })
        .to_string())
    }

    /// Applies one or more [`PerformanceEdit`] operations atomically in a single Undo step.
    ///
    /// A single-clip edit returns the full `inspect_performance` report (plus any warnings);
    /// track/multi-clip/batch edits return a compact summary.
    pub(super) fn agent_set_performance_edits(
        &mut self,
        edits: Vec<PerformanceEdit>,
    ) -> Result<String, String> {
        if edits.is_empty() {
            return Err("Supply at least one target edit (clip/track/clips or edits)".into());
        }
        if edits.len() > 64 {
            return Err("Apply at most 64 performance edits at once".into());
        }
        self.reload_performance_presets();

        // Phase 1: resolve and validate every edit before mutating the project.
        struct PlannedClipEdit {
            clip: ClipId,
            voice: Option<String>,
            outer: Vec<NoteTransform>,
            preset_name: Option<String>,
            skipped: Vec<&'static str>,
            swing_changed: bool,
            unsuited_before: Vec<ResetStage>,
        }

        // Track staged clip transforms in case the same clip appears twice in one batch.
        let mut staged: std::collections::BTreeMap<ClipId, Vec<NoteTransform>> =
            std::collections::BTreeMap::new();
        let mut planned: Vec<PlannedClipEdit> = Vec::new();
        let mut first_clip: Option<ClipId> = None;

        for edit in edits {
            let target_ways = usize::from(edit.clip.is_some())
                + usize::from(edit.track.is_some())
                + usize::from(!edit.clips.is_empty());
            if target_ways != 1 {
                return Err("Supply exactly one of clip, track or clips on each edit".into());
            }
            if edit.preset.is_none() && edit.settings.is_none() {
                return Err("Supply preset, settings, or both on each edit".into());
            }
            if let Some(patch) = &edit.settings {
                patch.validate()?;
                if !has_update(&serde_json::to_value(patch).map_err(|e| e.to_string())?) {
                    return Err(
                        "Supply at least one performance setting or an explicit reset stage".into(),
                    );
                }
            }
            let listed_preset = if let Some(name) = &edit.preset {
                Some(self.performance_preset(name).ok_or_else(|| {
                    let names: Vec<_> = auris_core::builtin_performance_presets()
                        .into_iter()
                        .map(|p| p.name)
                        .collect();
                    format!(
                        "No preset is named '{}'; built-ins: {}",
                        name.trim(),
                        names.join(", ")
                    )
                })?)
            } else {
                None
            };

            let target_clips: Vec<ClipId> = if let Some(cid) = edit.clip {
                if self.project().midi_clip(ClipId(cid)).is_none() {
                    return Err(format!("Unknown MIDI clip ID {cid}"));
                }
                vec![ClipId(cid)]
            } else if let Some(tid) = edit.track {
                let t = self
                    .project()
                    .track(TrackId(tid))
                    .ok_or_else(|| format!("Unknown track ID {tid}"))?;
                let list = t
                    .kind
                    .note_clips()
                    .ok_or("Choose an instrument, drum or singer track")?;
                if list.is_empty() {
                    return Err(format!("Track {tid} has no MIDI clips"));
                }
                list.iter().map(|c| c.id).collect()
            } else {
                if edit.clips.len() > 64 {
                    return Err("Apply at most 64 clips per edit".into());
                }
                let mut seen = std::collections::BTreeSet::new();
                let mut ids = Vec::with_capacity(edit.clips.len());
                for id in edit.clips {
                    if !seen.insert(id) {
                        return Err(format!("Duplicate clip ID {id}"));
                    }
                    if self.project().midi_clip(ClipId(id)).is_none() {
                        return Err(format!("Unknown MIDI clip ID {id}"));
                    }
                    ids.push(ClipId(id));
                }
                ids
            };

            let swing_changed = edit.preset.is_some()
                || edit.settings.as_ref().is_some_and(|p| {
                    p.swing_percent.is_some()
                        || p.swing_grid.is_some()
                        || p.reset.contains(&ResetStage::Swing)
                });

            for cid in target_clips {
                first_clip.get_or_insert(cid);
                let (base_scope, melodic) =
                    self.performance_scope(cid, edit.drum_voice.as_deref())?;
                let current_outer = staged
                    .get(&cid)
                    .cloned()
                    .unwrap_or_else(|| self.clip_transforms(cid).unwrap_or_default().to_vec());
                let current_scope = if let Some(voice) = edit.drum_voice.as_deref() {
                    current_outer
                        .iter()
                        .find_map(|s| match s {
                            NoteTransform::ForDrumVoice {
                                voice: held,
                                transforms,
                            } if held == voice => Some(transforms.clone()),
                            _ => None,
                        })
                        .unwrap_or(base_scope)
                } else {
                    current_outer.clone()
                };
                let before_families: Vec<ResetStage> =
                    current_scope.iter().filter_map(family).collect();

                let (mut stack, skipped, preset_name) = if let Some(listed) = &listed_preset {
                    let (mut stack, skipped) = listed.preset.stack_for(cid.0, melodic);
                    if listed.builtin
                        && listed.preset.name == "lead_guitar"
                        && let Some((_, clip)) = self.project().midi_clip(cid)
                    {
                        effects::fit_lead_gestures(clip, self.project(), &mut stack);
                    }
                    if edit.drum_voice.is_some() {
                        stack.retain(|s| !matches!(s, NoteTransform::ForDrumVoice { .. }));
                    }
                    (stack, skipped, Some(listed.preset.name.clone()))
                } else {
                    (current_scope, Vec::new(), None)
                };

                if let Some(patch) = &edit.settings {
                    stack = self.patched_stack(stack, melodic, cid.0, patch)?;
                }

                let mut outer = current_outer;
                scope_into(&mut outer, edit.drum_voice.as_deref(), stack);
                staged.insert(cid, outer.clone());
                planned.push(PlannedClipEdit {
                    clip: cid,
                    voice: edit.drum_voice.clone(),
                    outer,
                    preset_name,
                    skipped,
                    swing_changed,
                    unsuited_before: before_families,
                });
            }
        }

        let single_clip_response = planned.len() == 1;
        let any_swing_changed = planned.iter().any(|p| p.swing_changed);

        // Phase 2: apply all updates in a single atomic Undo transaction.
        let anchor = first_clip.expect("non-empty edits");
        self.begin_transaction(crate::Edit::SetClipTransforms(anchor));
        let mut updated_clips: Vec<u64> = Vec::new();
        let mut applied_presets: Vec<String> = Vec::new();
        let mut total_skipped: Vec<&'static str> = Vec::new();
        let mut instrument_warnings: Vec<String> = Vec::new();

        for item in &planned {
            if let Err(err) = self.set_clip_transforms(item.clip, item.outer.clone()) {
                self.revert_transaction();
                return Err(err.to_string());
            }
            if !updated_clips.contains(&item.clip.0) {
                updated_clips.push(item.clip.0);
            }
            if let Some(name) = &item.preset_name
                && !applied_presets.contains(name)
            {
                applied_presets.push(name.clone());
            }
            for s in &item.skipped {
                if !total_skipped.contains(s) {
                    total_skipped.push(s);
                }
            }
            if item
                .outer
                .iter()
                .any(|t| matches!(t, NoteTransform::Strum { .. }))
                && let Some((_, clip)) = self.project().midi_clip(item.clip)
                && let Some(ms) =
                    effects::written_stroke(clip, self.project().tempo_map.bpm_at(clip.start))
            {
                instrument_warnings.push(format!("Clip {} already spreads attacks by up to {ms:.1} ms. Inspect before layering strum. Use recipe strum=0 for alternating strokes, or preserve the written roll.",item.clip.0));
            }
            // Warn on newly introduced unsuited stages when explicit settings were supplied.
            if item.preset_name.is_none() {
                let instrument = self.performance_family(item.clip);
                let after = self
                    .performance_scope(item.clip, item.voice.as_deref())
                    .map(|(s, _)| s.iter().filter_map(family).collect::<Vec<_>>())
                    .unwrap_or_default();
                let mut unsuited: Vec<ResetStage> = after
                    .into_iter()
                    .filter(|stage| {
                        !item.unsuited_before.contains(stage)
                            && !crate::performance_presets::stage_suits(instrument, *stage)
                    })
                    .collect();
                unsuited.dedup();
                if !unsuited.is_empty() {
                    let names = serde_json::to_value(&unsuited).map_err(|e| e.to_string())?;
                    instrument_warnings.push(format!(
                        "Clip {}: applied {names}, which is not typical for {}; suited_stages lists what is.",
                        item.clip.0,
                        instrument.name()
                    ));
                }
            }
        }
        self.end_transaction();

        let swing_warning = any_swing_changed
            .then(|| mixed_swing(self.project()))
            .flatten();

        if single_clip_response {
            let item = &planned[0];
            let mut report: serde_json::Value = serde_json::from_str(
                &self.agent_inspect_performance(item.clip, item.voice.as_deref())?,
            )
            .map_err(|e| e.to_string())?;
            if let Some(name) = &item.preset_name {
                report["applied_preset"] = name.clone().into();
            }
            if !item.skipped.is_empty() {
                report["skipped_stages"] = item.skipped.clone().into();
            }
            if let Some(warning) = swing_warning {
                report["swing_warning"] = warning.into();
            }
            if let Some(warning) = instrument_warnings.into_iter().next() {
                report["instrument_warning"] = warning.into();
            }
            return Ok(report.to_string());
        }

        let mut summary = serde_json::json!({
            "clips_updated": updated_clips,
            "count": updated_clips.len(),
        });
        if !applied_presets.is_empty() {
            summary["applied_presets"] = applied_presets.into();
        }
        if !total_skipped.is_empty() {
            summary["skipped_stages"] = total_skipped.into();
        }
        if let Some(warning) = swing_warning {
            summary["swing_warning"] = warning.into();
        }
        if !instrument_warnings.is_empty() {
            summary["instrument_warnings"] = instrument_warnings.into();
        }
        Ok(summary.to_string())
    }

    pub(crate) fn patched_stack(
        &self,
        mut stack: Vec<NoteTransform>,
        melodic: bool,
        seed: u64,
        patch: &PerformancePatch,
    ) -> Result<Vec<NoteTransform>, String> {
        if !melodic && patch.pitch.is_some() {
            return Err("Automatic pitch controls require a melodic instrument clip".into());
        }
        stack.retain(|stage| !patch.reset.iter().any(|kind| family(stage) == Some(*kind)));
        if let Some(amount) = patch.humanize {
            let mut settings = expression(&stack, seed);
            let peak = settings.timing.max(settings.velocity);
            if peak > 0.0 {
                settings.timing *= amount / peak;
                settings.velocity *= amount / peak;
            } else {
                settings.timing = amount;
                settings.velocity = amount;
            }
            let keep = settings
                != Expression {
                    seed: settings.seed,
                    ..Default::default()
                };
            replace(
                &mut stack,
                ResetStage::Expression,
                keep.then_some(NoteTransform::Expression { settings }),
            );
        }
        if let Some(update) = &patch.expression {
            let settings = merge(expression(&stack, seed), update)?;
            replace(
                &mut stack,
                ResetStage::Expression,
                Some(NoteTransform::Expression { settings }),
            );
        }
        if patch.swing_percent.is_some() || patch.swing_grid.is_some() {
            let (percent, subdivision) = stack
                .iter()
                .find_map(|s| match s {
                    NoteTransform::Swing {
                        percent,
                        subdivision,
                    } => Some((*percent, *subdivision)),
                    _ => None,
                })
                .unwrap_or((50, Subdivision::Sixteenth));
            let percent = patch.swing_percent.unwrap_or(percent);
            replace(
                &mut stack,
                ResetStage::Swing,
                (percent > 50).then_some(NoteTransform::Swing {
                    percent,
                    subdivision: patch.swing_grid.unwrap_or(subdivision),
                }),
            );
        }
        if let Some(amount) = patch.gate {
            replace(
                &mut stack,
                ResetStage::Gate,
                (amount < 1.0).then_some(NoteTransform::Gate { amount }),
            );
        }
        if let Some(amount) = patch.legato {
            replace(
                &mut stack,
                ResetStage::Legato,
                (amount > 0.0).then_some(NoteTransform::Legato { amount }),
            );
        }
        if patch.contour.is_some()
            || patch.voicing.is_some()
            || patch.articulation.is_some()
            || patch.register.is_some()
        {
            let mut settings = interpretation(&stack);
            if let Some(v) = patch.contour {
                settings.contour = v;
            }
            if let Some(v) = patch.voicing {
                settings.voicing = v;
            }
            if let Some(v) = patch.articulation {
                settings.articulate = v;
            }
            if let Some(v) = patch.register {
                settings.register = v;
            }
            replace(
                &mut stack,
                ResetStage::Interpretation,
                settings
                    .is_active()
                    .then_some(NoteTransform::Interpretation { settings }),
            );
        }
        if let Some(update) = &patch.dynamics {
            let settings = merge(dynamics(&stack), update)?;
            replace(
                &mut stack,
                ResetStage::Dynamics,
                settings
                    .is_active()
                    .then_some(NoteTransform::Dynamics { settings }),
            );
        }
        if let Some(fraction) = patch.shape {
            let parts = ShapeParts::of(&stack);
            let next = parts.scaled(fraction, melodic);
            if next.contour != parts.contour {
                let mut settings = interpretation(&stack);
                settings.contour = next.contour;
                replace(
                    &mut stack,
                    ResetStage::Interpretation,
                    settings
                        .is_active()
                        .then_some(NoteTransform::Interpretation { settings }),
                );
            }
            if next.swell != parts.swell || next.accent != parts.accent {
                let mut settings = expression(&stack, seed);
                settings.swell = next.swell;
                settings.accent = next.accent;
                replace(
                    &mut stack,
                    ResetStage::Expression,
                    Some(NoteTransform::Expression { settings }),
                );
            }
        }
        if let Some(update) = &patch.strum {
            let settings = merge(strum(&stack), update)?;
            replace(
                &mut stack,
                ResetStage::Strum,
                Some(NoteTransform::Strum { settings }),
            );
        }
        if let Some(update) = &patch.ghost {
            let mut settings = merge(ghost(&stack, seed), update)?;
            if update.clear_target_pitch == Some(true) {
                settings.target_pitch = None;
            }
            replace(
                &mut stack,
                ResetStage::Ghost,
                Some(NoteTransform::Ghost { settings }),
            );
        }
        if let Some(update) = &patch.harmonize {
            if !melodic {
                return Err("harmonize applies to melodic instrument tracks, not drums".into());
            }
            let settings = merge(harmonize_settings(&stack), update)?;
            replace(
                &mut stack,
                ResetStage::Harmonize,
                Some(NoteTransform::Harmonize { settings }),
            );
        }
        if let Some(update) = &patch.arpeggiate {
            if !melodic {
                return Err("arpeggiate applies to melodic instrument tracks, not drums".into());
            }
            let settings = merge(arpeggiate_settings(&stack, seed), update)?;
            replace(
                &mut stack,
                ResetStage::Arpeggiate,
                Some(NoteTransform::Arpeggiate { settings }),
            );
        }
        if let Some(update) = &patch.note_repeat {
            let settings = merge(note_repeat_settings(&stack), update)?;
            replace(
                &mut stack,
                ResetStage::NoteRepeat,
                Some(NoteTransform::NoteRepeat { settings }),
            );
        }
        if let Some(update) = &patch.pitch {
            let settings = stack
                .iter()
                .find_map(|s| match s {
                    NoteTransform::Pitch { settings } => Some(settings.clone()),
                    _ => None,
                })
                .unwrap_or_default();
            let settings = merge(settings, update)?;
            replace(
                &mut stack,
                ResetStage::Pitch,
                Some(NoteTransform::Pitch { settings }),
            );
        }
        Ok(stack)
    }
}

/// Writes `stack` into `outer`: as the whole clip's stages, or as one drum writer's scope.
fn scope_into(outer: &mut Vec<NoteTransform>, voice: Option<&str>, stack: Vec<NoteTransform>) {
    if let Some(voice) = voice {
        let at = outer.iter().position(
            |s| matches!(s, NoteTransform::ForDrumVoice { voice: held, .. } if held == voice),
        );
        match (at, stack.is_empty()) {
            (Some(at), _) => {
                outer[at] = NoteTransform::ForDrumVoice {
                    voice: voice.into(),
                    transforms: stack,
                }
            }
            (None, false) => {
                let at = outer
                    .iter()
                    .position(|s| rank(s) > 5)
                    .unwrap_or(outer.len());
                outer.insert(
                    at,
                    NoteTransform::ForDrumVoice {
                        voice: voice.into(),
                        transforms: stack,
                    },
                );
            }
            (None, true) => {}
        }
    } else {
        *outer = stack;
    }
}

/// Says which tracks are swung differently, when the song's parts disagree about swing.
pub(crate) fn mixed_swing(project: &auris_core::Project) -> Option<String> {
    let mut feels: std::collections::BTreeMap<String, Vec<&str>> = Default::default();
    for track in &project.tracks {
        let Some(clips) = track.kind.note_clips() else {
            continue;
        };
        let mut seen = std::collections::BTreeSet::new();
        for clip in clips.iter().filter(|clip| !clip.notes.is_empty()) {
            let feel = clip
                .transforms
                .iter()
                .filter(|slot| slot.enabled)
                .find_map(|slot| match &slot.transform {
                    NoteTransform::Swing {
                        percent,
                        subdivision,
                    } if *percent > 50 => Some(format!("{percent}% {}", subdivision.name())),
                    _ => None,
                })
                .unwrap_or_else(|| "straight".to_owned());
            if seen.insert(feel.clone()) {
                feels.entry(feel).or_default().push(&track.name);
            }
        }
    }
    (feels.len() > 1).then(|| {
        let parts: Vec<String> = feels
            .iter()
            .map(|(feel, tracks)| format!("{feel}: {}", tracks.join(", ")))
            .collect();
        format!(
            "Parts disagree about swing ({}). Give every part sharing the grid, vocal included, the same swing, or leave them all straight.",
            parts.join("; ")
        )
    })
}

/// Edits selected controls without rewriting a clip's stored notes.
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct PerformancePatch {
    /// Remove selected stage families before applying the supplied edits.
    #[schemars(length(max = 12))]
    pub reset: Vec<ResetStage>,
    /// Combined timing/velocity wander, 0..1; individual expression fields override it.
    #[schemars(range(min = 0, max = 1))]
    pub humanize: Option<f32>,
    /// How shaped the playing is, 0..1: scales contour, expression.swell and expression.accent
    /// together. Not combinable with those three fields.
    #[schemars(range(min = 0, max = 1))]
    pub shape: Option<f32>,
    /// Offbeat position, 50..75 percent; 50 is straight. Give every swung part the same swing.
    #[schemars(range(min = 50, max = 75))]
    pub swing_percent: Option<u8>,
    /// Swing subdivision.
    #[schemars(with = "Option<String>", extend("enum" = ["eighth","sixteenth","eighth-triplet","sixteenth-triplet",null]))]
    pub swing_grid: Option<Subdivision>,
    /// Held fraction of written note lengths, 0.05..1.
    #[schemars(range(min = 0.05, max = 1))]
    pub gate: Option<f32>,
    /// Legato strength, 0..1; 0 removes it. Extends each note toward the next onset, filling gaps and rests.
    #[schemars(range(min = 0, max = 1))]
    pub legato: Option<f32>,
    /// Melodic contour strength, 0..1 (part of Interpretation).
    #[schemars(range(min = 0, max = 1))]
    pub contour: Option<f32>,
    /// Chord voicing strength, 0..1: brings out the top voice (part of Interpretation).
    #[schemars(range(min = 0, max = 1))]
    pub voicing: Option<f32>,
    /// Contextual articulation strength, 0..1: steps overlap, leaps breathe, repeats lift (part of Interpretation).
    #[schemars(range(min = 0, max = 1))]
    pub articulation: Option<f32>,
    /// Pitch-register velocity tilt, -1..1: positive plays higher pitches stronger and lower pitches softer relative to the clip's median pitch (part of Interpretation).
    #[schemars(range(min = -1, max = 1))]
    pub register: Option<f32>,
    /// Score dynamic-marking performance settings (applies clip markings placed via edit_dynamics).
    pub dynamics: Option<DynamicsPatch>,
    /// Independent timing, velocity, phrase dynamics, ensemble motion and push/lay-back delay.
    pub expression: Option<ExpressionPatch>,
    /// Chord-stroke and strumming settings.
    pub strum: Option<StrumPatch>,
    /// Ghost-note and brush settings.
    pub ghost: Option<GhostPatch>,
    /// Harmoniser settings (adds a harmony voice following the song's scale, chord, or fixed interval).
    pub harmonize: Option<HarmonizePatch>,
    /// Arpeggiator settings (turns held chords into rhythmic arpeggio patterns).
    pub arpeggiate: Option<ArpeggiatePatch>,
    /// Note-repeat settings (subdivides sustained notes into rhythmic repetitions or rolls).
    pub note_repeat: Option<NoteRepeatPatch>,
    /// Automatic pitch and brightness gestures for melodic instrument tracks.
    pub pitch: Option<PitchPatch>,
}

/// Score dynamic-marking performance edits; omitted fields preserve their current values.
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct DynamicsPatch {
    /// How strongly dynamic markings shape note velocity and expression, 0..1.
    #[schemars(range(min = 0, max = 1))]
    pub amount: Option<f32>,
    /// Dynamic contrast spread from ppp to fff, 0..1 (0.6 matches standard notation steps).
    #[schemars(range(min = 0, max = 1))]
    pub contrast: Option<f32>,
    /// Also derive a smooth CC11 (Expression) curve for sustained instruments across hairpins.
    pub continuous: Option<bool>,
}

/// Independent expression edits; omitted fields preserve their current values.
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ExpressionPatch {
    /// Timing wander, 0..1.
    #[schemars(range(min = 0, max = 1))]
    pub timing: Option<f32>,
    /// Velocity wander, 0..1.
    #[schemars(range(min = 0, max = 1))]
    pub velocity: Option<f32>,
    /// Phrase dynamics arch, 0..1.
    #[schemars(range(min = 0, max = 1))]
    pub swell: Option<f32>,
    /// Beat emphasis; negative emphasizes offbeats.
    #[schemars(range(min = -1, max = 1))]
    pub accent: Option<f32>,
    /// Ensemble motion blend, 0..1.
    #[schemars(range(min = 0, max = 1))]
    pub shared: Option<f32>,
    /// Ensemble group identity.
    pub group: Option<u64>,
    /// Push (negative) or lay-back delay (positive) in milliseconds, -50..50.
    #[schemars(range(min = -50, max = 50))]
    pub delay_ms: Option<f32>,
    /// Private random take identity.
    pub seed: Option<u64>,
}

/// Chord-stroke edits; omitted fields preserve their current values.
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct StrumPatch {
    /// Time between first and last struck pitches in milliseconds (under ~15 ms sounds simultaneous).
    #[schemars(range(min = 0, max = 100))]
    pub spread_ms: Option<f32>,
    /// Time between adjacent struck pitches in ms; when positive it replaces spread_ms.
    #[schemars(range(min = 0, max = 30))]
    pub string_ms: Option<f32>,
    /// How far each stroke's speed and string spacing wander, 0..1.
    #[schemars(range(min = 0, max = 1))]
    pub variation: Option<f32>,
    /// Stroke direction.
    #[schemars(with = "Option<String>", extend("enum" = ["low_to_high","high_to_low","alternate",null]))]
    pub direction: Option<StrokeDirection>,
    /// Alternating-hand clock.
    #[schemars(with = "Option<String>", extend("enum" = ["attacks","eighths","sixteenths",null]))]
    pub clock: Option<StrumClock>,
    /// Highest notes used on an upstroke; zero uses the whole chord.
    #[schemars(range(min = 0, max = 4))]
    pub up_notes: Option<u8>,
    /// Upstroke relative velocity, 0..1.
    #[schemars(range(min = 0, max = 1))]
    pub up_velocity: Option<f32>,
    /// Lower-pitch downstroke emphasis, 0..1.
    #[schemars(range(min = 0, max = 1))]
    pub low_accent: Option<f32>,
}

/// Ghost-note edits; omitted fields preserve their current values.
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct GhostPatch {
    /// Placement probability, independent of loudness.
    #[schemars(range(min = 0, max = 1))]
    pub density: Option<f32>,
    /// Relative ghost-note velocity, 0..1.
    #[schemars(range(min = 0, max = 1))]
    pub velocity: Option<f32>,
    /// Ghost length in milliseconds.
    #[schemars(range(min = 1, max = 100))]
    pub length_ms: Option<f32>,
    /// Candidate placement pattern.
    #[schemars(with = "Option<String>", extend("enum" = ["sixteenths","offbeats","pickup","repeating",null]))]
    pub pattern: Option<GhostPattern>,
    /// Variation between bar and loop repetitions.
    #[schemars(range(min = 0, max = 1))]
    pub variation: Option<f32>,
    /// Preserve long gaps and the phrase tail.
    pub preserve_rests: Option<bool>,
    /// Largest gap to fill, in quarter-note beats.
    #[schemars(range(min = 0, max = 64))]
    pub max_gap_beats: Option<f32>,
    /// Restrict ghosts to one existing MIDI pitch.
    #[schemars(range(min = 0, max = 127))]
    pub target_pitch: Option<u8>,
    /// Set true to return to chord ghosts; omit target_pitch when clearing.
    pub clear_target_pitch: Option<bool>,
    /// Stored random take identity.
    pub seed: Option<u64>,
}

/// Harmoniser edits; omitted fields preserve their current values.
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct HarmonizePatch {
    /// Pitch selection mode: scale, chord, or chromatic.
    #[schemars(with = "Option<String>", extend("enum" = ["scale","chord","chromatic",null]))]
    pub mode: Option<HarmonizeMode>,
    /// Musical interval above (+) or below (-) the source note (-8..-2 or 2..8).
    #[schemars(range(min = -8, max = 8))]
    pub interval: Option<i8>,
    /// Relative velocity of the harmony voice, 0..1.5.
    #[schemars(range(min = 0, max = 1.5))]
    pub velocity: Option<f32>,
    /// Keep original notes alongside the harmony voice.
    pub keep_original: Option<bool>,
    /// Optional delay on the harmony voice in milliseconds, 0..50.
    #[schemars(range(min = 0, max = 50))]
    pub spread_ms: Option<f32>,
}

/// Arpeggiator edits; omitted fields preserve their current values.
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ArpeggiatePatch {
    /// Rhythmic step duration.
    #[schemars(with = "Option<String>", extend("enum" = ["quarter","eighth","eighth_triplet","sixteenth","sixteenth_triplet","thirty_second",null]))]
    pub rate: Option<StepRate>,
    /// Pitch traversal order.
    #[schemars(with = "Option<String>", extend("enum" = ["up","down","up_down","down_up","random",null]))]
    pub pattern: Option<ArpPattern>,
    /// Number of octaves to span upward, 1..4.
    #[schemars(range(min = 1, max = 4))]
    pub octaves: Option<u8>,
    /// Held fraction of each step, 0.05..1.
    #[schemars(range(min = 0.05, max = 1))]
    pub gate: Option<f32>,
    /// Whether stepping stays locked to beats or resets on chord changes.
    #[schemars(with = "Option<String>", extend("enum" = ["beat_sync","chord_change",null]))]
    pub reset: Option<ArpReset>,
    /// Random seed used by the random pattern.
    pub seed: Option<u64>,
}

/// Note-repeat edits; omitted fields preserve their current values.
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct NoteRepeatPatch {
    /// Repetition interval.
    #[schemars(with = "Option<String>", extend("enum" = ["quarter","eighth","eighth_triplet","sixteenth","sixteenth_triplet","thirty_second",null]))]
    pub rate: Option<StepRate>,
    /// Minimum written note length to subdivide.
    #[schemars(with = "Option<String>", extend("enum" = ["all","eighth","quarter","half",null]))]
    pub min_length: Option<RepeatMinLength>,
    /// Held fraction of each repetition step, 0.1..1.
    #[schemars(range(min = 0.1, max = 1))]
    pub gate: Option<f32>,
    /// Velocity contour across repetitions.
    #[schemars(with = "Option<String>", extend("enum" = ["flat","crescendo","decrescendo","accent_beat",null]))]
    pub curve: Option<RepeatCurve>,
    /// Align repetitions to the clip's beat grid rather than each note's start.
    pub sync_to_grid: Option<bool>,
}

/// Automatic pitch and brightness gesture edits.
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct PitchPatch {
    /// Scoop depth in semitones.
    #[schemars(range(min = 0, max = 4))]
    pub scoop: Option<f32>,
    /// Scoop duration in milliseconds.
    #[schemars(range(min = 10, max = 300))]
    pub scoop_ms: Option<f32>,
    /// Vibrato depth in semitones.
    #[schemars(range(min = 0, max = 1))]
    pub vibrato: Option<f32>,
    /// Vibrato frequency in Hz.
    #[schemars(range(min = 2, max = 9))]
    pub vibrato_hz: Option<f32>,
    /// Vibrato onset delay in milliseconds.
    #[schemars(range(min = 0, max = 1000))]
    pub vibrato_delay_ms: Option<f32>,
    /// Release fall depth in semitones.
    #[schemars(range(min = 0, max = 12))]
    pub fall: Option<f32>,
    /// Release fall duration in milliseconds.
    #[schemars(range(min = 10, max = 500))]
    pub fall_ms: Option<f32>,
    /// Continuous pitch-bend connection duration on each side of a qualifying melodic boundary.
    #[schemars(range(min = 0, max = 250))]
    pub glide_ms: Option<f32>,
    /// Velocity-mapped brightness darkening via CC74, 0..1.
    #[schemars(range(min = 0, max = 1))]
    pub brightness: Option<f32>,
    /// Uneven vibrato variation, 0..1.
    #[schemars(range(min = 0, max = 1))]
    pub vibrato_variation: Option<f32>,
    /// Expressive intonation, 0..1.
    #[schemars(range(min = 0, max = 1))]
    pub intonation: Option<f32>,
}

/// A family of performance stages to remove explicitly.
///
/// Also the vocabulary [`stage_suits`](crate::performance_presets::stage_suits) answers in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ResetStage {
    /// Remove swing.
    Swing,
    /// Remove gate.
    Gate,
    /// Remove score-reading interpretation (contour, voicing, articulation, register).
    Interpretation,
    /// Remove dynamic-marking performance stage.
    Dynamics,
    /// Remove ghost notes / brushes.
    Ghost,
    /// Remove chord strum / roll.
    Strum,
    /// Remove harmoniser.
    Harmonize,
    /// Remove arpeggiator.
    Arpeggiate,
    /// Remove note repeat.
    NoteRepeat,
    /// Remove expression (wander, swell, accent, shared motion, delay).
    Expression,
    /// Remove legato.
    Legato,
    /// Remove pitch and brightness gestures.
    Pitch,
}

impl ResetStage {
    /// The family a stored stage belongs to, or none for a drum writer's scoped stack.
    pub fn of(stage: &NoteTransform) -> Option<ResetStage> {
        family(stage)
    }

    /// Every stage family, in the order the stack plays them.
    pub const ALL: [ResetStage; 12] = [
        Self::Harmonize,
        Self::Arpeggiate,
        Self::NoteRepeat,
        Self::Swing,
        Self::Gate,
        Self::Interpretation,
        Self::Dynamics,
        Self::Ghost,
        Self::Strum,
        Self::Expression,
        Self::Legato,
        Self::Pitch,
    ];
}

fn bounded(name: &str, value: f64, min: f64, max: f64) -> Result<(), String> {
    if !value.is_finite() || value < min || value > max {
        return Err(format!("{name} must be finite and within {min}..{max}"));
    }
    Ok(())
}

impl PerformancePatch {
    fn validate(&self) -> Result<(), String> {
        if self.reset.len() > 12 {
            return Err("reset accepts at most 12 stage families".into());
        }
        let fields = serde_json::to_value(self).map_err(|e| e.to_string())?;
        for name in [
            "dynamics",
            "expression",
            "strum",
            "ghost",
            "harmonize",
            "arpeggiate",
            "note_repeat",
            "pitch",
        ] {
            if !fields[name].is_null() && !has_update(&fields[name]) {
                return Err(format!("Supply at least one {name} setting or omit {name}"));
            }
        }
        if let Some(value) = self.humanize {
            bounded("PerformancePatch.humanize", value as f64, 0.0, 1.0)?;
        }
        if let Some(value) = self.shape {
            bounded("PerformancePatch.shape", value as f64, 0.0, 1.0)?;
            let expression = self.expression.as_ref();
            if self.contour.is_some()
                || expression.is_some_and(|e| e.swell.is_some() || e.accent.is_some())
            {
                return Err(
                    "shape scales contour, expression.swell and expression.accent together; supply shape or those fields, not both".into(),
                );
            }
        }
        if let Some(value) = self.swing_percent {
            bounded("PerformancePatch.swing_percent", value as f64, 50.0, 75.0)?;
        }
        if let Some(value) = self.gate {
            bounded("PerformancePatch.gate", value as f64, 0.05, 1.0)?;
        }
        for (name, value) in [
            ("PerformancePatch.contour", self.contour),
            ("PerformancePatch.voicing", self.voicing),
            ("PerformancePatch.articulation", self.articulation),
            ("PerformancePatch.legato", self.legato),
        ] {
            if let Some(value) = value {
                bounded(name, value as f64, 0.0, 1.0)?;
            }
        }
        if let Some(value) = self.register {
            bounded("PerformancePatch.register", value as f64, -1.0, 1.0)?;
        }
        if let Some(patch) = &self.dynamics {
            patch.validate()?;
        }
        if let Some(patch) = &self.expression {
            patch.validate()?;
        }
        if let Some(patch) = &self.strum {
            patch.validate()?;
        }
        if let Some(patch) = &self.ghost {
            patch.validate()?;
        }
        if let Some(patch) = &self.harmonize {
            patch.validate()?;
        }
        if let Some(patch) = &self.arpeggiate {
            patch.validate()?;
        }
        if let Some(patch) = &self.note_repeat {
            patch.validate()?;
        }
        if let Some(patch) = &self.pitch {
            patch.validate()?;
        }
        Ok(())
    }
}

impl HarmonizePatch {
    fn validate(&self) -> Result<(), String> {
        if let Some(interval) = self.interval
            && (!(-8..=8).contains(&interval) || interval == 0 || interval.abs() == 1)
        {
            return Err("HarmonizePatch.interval must be between -8 and -2, or 2 and 8".into());
        }
        if let Some(value) = self.velocity {
            bounded("HarmonizePatch.velocity", value as f64, 0.0, 1.5)?;
        }
        if let Some(value) = self.spread_ms {
            bounded("HarmonizePatch.spread_ms", value as f64, 0.0, 50.0)?;
        }
        Ok(())
    }
}

impl ArpeggiatePatch {
    fn validate(&self) -> Result<(), String> {
        if let Some(octaves) = self.octaves {
            bounded("ArpeggiatePatch.octaves", octaves as f64, 1.0, 4.0)?;
        }
        if let Some(value) = self.gate {
            bounded("ArpeggiatePatch.gate", value as f64, 0.05, 1.0)?;
        }
        Ok(())
    }
}

impl NoteRepeatPatch {
    fn validate(&self) -> Result<(), String> {
        if let Some(value) = self.gate {
            bounded("NoteRepeatPatch.gate", value as f64, 0.1, 1.0)?;
        }
        Ok(())
    }
}

impl DynamicsPatch {
    fn validate(&self) -> Result<(), String> {
        if let Some(value) = self.amount {
            bounded("DynamicsPatch.amount", value as f64, 0.0, 1.0)?;
        }
        if let Some(value) = self.contrast {
            bounded("DynamicsPatch.contrast", value as f64, 0.0, 1.0)?;
        }
        Ok(())
    }
}

impl ExpressionPatch {
    fn validate(&self) -> Result<(), String> {
        if let Some(value) = self.timing {
            bounded("ExpressionPatch.timing", value as f64, 0.0, 1.0)?;
        }
        if let Some(value) = self.velocity {
            bounded("ExpressionPatch.velocity", value as f64, 0.0, 1.0)?;
        }
        if let Some(value) = self.swell {
            bounded("ExpressionPatch.swell", value as f64, 0.0, 1.0)?;
        }
        if let Some(value) = self.accent {
            bounded("ExpressionPatch.accent", value as f64, -1.0, 1.0)?;
        }
        if let Some(value) = self.shared {
            bounded("ExpressionPatch.shared", value as f64, 0.0, 1.0)?;
        }
        if let Some(value) = self.delay_ms {
            bounded("ExpressionPatch.delay_ms", value as f64, -50.0, 50.0)?;
        }
        Ok(())
    }
}

impl StrumPatch {
    fn validate(&self) -> Result<(), String> {
        if let Some(value) = self.spread_ms {
            bounded("StrumPatch.spread_ms", value as f64, 0.0, 100.0)?;
        }
        if let Some(value) = self.string_ms {
            bounded(
                "StrumPatch.string_ms",
                value as f64,
                0.0,
                f64::from(auris_core::MAX_STRING_MS),
            )?;
        }
        if let Some(value) = self.variation {
            bounded("StrumPatch.variation", value as f64, 0.0, 1.0)?;
        }
        if let Some(value) = self.up_notes {
            bounded("StrumPatch.up_notes", value as f64, 0.0, 4.0)?;
        }
        if let Some(value) = self.up_velocity {
            bounded("StrumPatch.up_velocity", value as f64, 0.0, 1.0)?;
        }
        if let Some(value) = self.low_accent {
            bounded("StrumPatch.low_accent", value as f64, 0.0, 1.0)?;
        }
        Ok(())
    }
}

impl GhostPatch {
    fn validate(&self) -> Result<(), String> {
        if let Some(value) = self.density {
            bounded("GhostPatch.density", value as f64, 0.0, 1.0)?;
        }
        if let Some(value) = self.velocity {
            bounded("GhostPatch.velocity", value as f64, 0.0, 1.0)?;
        }
        if let Some(value) = self.length_ms {
            bounded("GhostPatch.length_ms", value as f64, 1.0, 100.0)?;
        }
        if let Some(value) = self.variation {
            bounded("GhostPatch.variation", value as f64, 0.0, 1.0)?;
        }
        if let Some(value) = self.max_gap_beats {
            bounded("GhostPatch.max_gap_beats", value as f64, 0.0, 64.0)?;
        }
        if let Some(value) = self.target_pitch {
            bounded("GhostPatch.target_pitch", value as f64, 0.0, 127.0)?;
        }
        if self.clear_target_pitch == Some(true) && self.target_pitch.is_some() {
            return Err("Omit target_pitch when clear_target_pitch is true".into());
        }
        Ok(())
    }
}

impl PitchPatch {
    fn validate(&self) -> Result<(), String> {
        if let Some(value) = self.scoop {
            bounded("PitchPatch.scoop", value as f64, 0.0, 4.0)?;
        }
        if let Some(value) = self.scoop_ms {
            bounded("PitchPatch.scoop_ms", value as f64, 10.0, 300.0)?;
        }
        if let Some(value) = self.vibrato {
            bounded("PitchPatch.vibrato", value as f64, 0.0, 1.0)?;
        }
        if let Some(value) = self.vibrato_hz {
            bounded("PitchPatch.vibrato_hz", value as f64, 2.0, 9.0)?;
        }
        if let Some(value) = self.vibrato_delay_ms {
            bounded("PitchPatch.vibrato_delay_ms", value as f64, 0.0, 1000.0)?;
        }
        if let Some(value) = self.fall {
            bounded("PitchPatch.fall", value as f64, 0.0, 12.0)?;
        }
        if let Some(value) = self.fall_ms {
            bounded("PitchPatch.fall_ms", value as f64, 10.0, 500.0)?;
        }
        if let Some(value) = self.glide_ms {
            bounded("PitchPatch.glide_ms", value as f64, 0.0, 250.0)?;
        }
        for (name, value) in [
            ("PitchPatch.brightness", self.brightness),
            ("PitchPatch.vibrato_variation", self.vibrato_variation),
            ("PitchPatch.intonation", self.intonation),
        ] {
            if let Some(value) = value {
                bounded(name, value as f64, 0.0, 1.0)?;
            }
        }
        Ok(())
    }
}
