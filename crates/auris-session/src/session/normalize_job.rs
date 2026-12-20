//! Explicit Problems fixes measure detached renders and commit only after verification.
use super::{
    LIMITER_CEILING, MasterLimiter, OfflineOptions, PluginRegistry, Session, SessionError, TrackId,
    analyze_loudness, integrated_lufs, normalization_offset,
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

const CEILING: f32 = -1.0;

enum Pass {
    Mix,
    WithoutLimiter {
        lufs: Option<f32>,
        peak: f32,
    },
    Verify {
        offset: f32,
        before: (Option<f32>, f32),
    },
}

struct Plan {
    owner: Arc<PluginRegistry>,
    revision: u64,
    faders: Vec<(TrackId, f32)>,
    limiter: Option<MasterLimiter>,
    target: f32,
    ceiling: f32,
    pass: Pass,
}

/// One detached render for a user-requested mix normalization.
pub struct NormalizeJob {
    plan: Box<Plan>,
    render: Box<crate::RenderJob>,
    gpu: Option<Arc<auris_gpu::GpuContext>>,
}

/// A completed pass to return to the originating session.
pub struct NormalizeMeasurement {
    plan: Box<Plan>,
    lufs: Option<f32>,
    peak: f32,
}

impl NormalizeJob {
    /// Runs on a worker. Cancellation also invalidates a completed pass before acceptance.
    pub fn run(mut self, cancel: &AtomicBool) -> Result<NormalizeMeasurement, SessionError> {
        let mix = self.render.render(
            &OfflineOptions::whole_project(),
            &mut auris_engine::RenderProgress::default().cancelled_by(cancel),
        )?;
        if cancel.load(Ordering::Relaxed) {
            return Err(SessionError::LintStale);
        }
        let lufs = if !matches!(self.plan.pass, Pass::WithoutLimiter { .. }) {
            integrated_lufs(&mix)
        } else {
            None
        };
        let peak = analyze_loudness(self.gpu.as_deref(), &mix).true_peak_db();
        Ok(NormalizeMeasurement {
            plan: self.plan,
            lufs,
            peak,
        })
    }
}

impl Session {
    pub(crate) fn lint_normalization_target(&self) -> (f32, f32) {
        (
            crate::session::style_checks::style_checks(self.project.style).loudness_target(),
            CEILING,
        )
    }

    /// Starts the same style-specific normalization as the explicit Problems fix.
    pub fn begin_lint_normalization(
        &mut self,
        revision: u64,
    ) -> Result<NormalizeJob, SessionError> {
        let (target, ceiling) = self.lint_normalization_target();
        self.begin_normalization_job(revision, target, ceiling)
    }

    pub(crate) fn begin_normalization_job(
        &mut self,
        revision: u64,
        target: f32,
        ceiling: f32,
    ) -> Result<NormalizeJob, SessionError> {
        if self.revision() != revision || self.transaction.is_some() {
            return Err(SessionError::LintStale);
        }

        let plan = Box::new(Plan {
            owner: self.registry.clone(),
            revision,
            faders: self.normalization_faders(target, ceiling)?,
            limiter: self.leaning_limiter(),
            target,
            ceiling,
            pass: Pass::Mix,
        });
        Ok(NormalizeJob {
            plan,
            render: Box::new(self.render_job()),
            gpu: self.gpu.clone(),
        })
    }

    /// Returns another worker pass, or commits the verified settings as one undo step.
    pub fn continue_lint_normalization(
        &mut self,
        result: NormalizeMeasurement,
        cancel: &AtomicBool,
    ) -> Result<Option<NormalizeJob>, SessionError> {
        Ok(self
            .continue_normalization_job(result, cancel)?
            .continue_value())
    }

    pub(crate) fn continue_normalization_job(
        &mut self,
        result: NormalizeMeasurement,
        cancel: &AtomicBool,
    ) -> Result<std::ops::ControlFlow<String, NormalizeJob>, SessionError> {
        let NormalizeMeasurement {
            mut plan,
            lufs,
            peak,
        } = result;
        if !Arc::ptr_eq(&plan.owner, &self.registry)
            || plan.revision != self.revision()
            || self.transaction.is_some()
            || cancel.load(Ordering::Relaxed)
        {
            return Err(SessionError::LintStale);
        }
        if let Pass::Verify { offset, before } = plan.pass {
            self.begin_normalized_edit(plan.faders, plan.limiter.as_ref(), plan.ceiling, offset);
            self.end_transaction();
            let style = crate::session::style_checks::style_checks(self.project.style);
            let warning = crate::live_agent::off_style_target(Some(plan.target), style.loudness)
                .unwrap_or_default();
            return Ok(std::ops::ControlFlow::Break(
                crate::live_agent::normalization_reply(
                    plan.target,
                    plan.ceiling,
                    offset,
                    plan.limiter.is_some(),
                    before,
                    (lufs, peak),
                    &warning,
                ),
            ));
        }
        let mut project = self.project.clone();
        let limiter = plan.limiter.as_ref();
        let mut slot = if let Some(l) = limiter {
            Some(
                project
                    .master
                    .effects
                    .iter_mut()
                    .find(|s| s.id == l.slot)
                    .ok_or(SessionError::LintStale)?,
            )
        } else {
            None
        };
        if let (Pass::Mix, Some(effect)) = (&plan.pass, slot.as_deref_mut()) {
            effect.enabled = false;
            plan.pass = Pass::WithoutLimiter { lufs, peak };
        } else {
            let (loudness, wet, dry) = match plan.pass {
                Pass::WithoutLimiter { lufs, peak: wet } => (lufs, wet, Some(peak)),
                _ => (lufs, peak, None),
            };
            let offset = normalization_offset(
                &plan.faders,
                limiter,
                plan.target,
                plan.ceiling,
                loudness,
                wet,
                dry,
            )?;
            if let Some(effect) = slot {
                effect.state.params.insert(
                    LIMITER_CEILING.to_owned(),
                    (plan.ceiling - project.master.gain_db).clamp(-24., 0.),
                );
            }
            for (id, gain) in &plan.faders {
                project
                    .track_mut(*id)
                    .ok_or(SessionError::LintStale)?
                    .mixer
                    .gain_db = *gain + offset;
            }
            plan.pass = Pass::Verify {
                offset,
                before: (loudness, wet),
            };
        }
        Ok(std::ops::ControlFlow::Continue(NormalizeJob {
            plan,
            render: Box::new(self.job_for(project)),
            gpu: self.gpu.clone(),
        }))
    }
}
