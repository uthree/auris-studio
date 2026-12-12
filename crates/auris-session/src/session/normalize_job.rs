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
    WithoutLimiter { lufs: Option<f32>, peak: f32 },
    Verify(f32),
}

struct Plan {
    owner: Arc<PluginRegistry>,
    revision: u64,
    faders: Vec<(TrackId, f32)>,
    limiter: Option<MasterLimiter>,
    target: f32,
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
        let lufs = if matches!(self.plan.pass, Pass::Mix) {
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
        if self.revision() != revision || self.transaction.is_some() {
            return Err(SessionError::LintStale);
        }
        let (target, _) = self.lint_normalization_target();
        let plan = Box::new(Plan {
            owner: self.registry.clone(),
            revision,
            faders: self.normalization_faders(target, CEILING)?,
            limiter: self.leaning_limiter(),
            target,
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
        if let Pass::Verify(offset) = plan.pass {
            self.begin_normalized_edit(plan.faders, plan.limiter.as_ref(), CEILING, offset);
            self.end_transaction();
            return Ok(None);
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
                CEILING,
                loudness,
                wet,
                dry,
            )?;
            if let Some(effect) = slot {
                effect.state.params.insert(
                    LIMITER_CEILING.to_owned(),
                    (CEILING - project.master.gain_db).clamp(-24., 0.),
                );
            }
            for (id, gain) in &plan.faders {
                project
                    .track_mut(*id)
                    .ok_or(SessionError::LintStale)?
                    .mixer
                    .gain_db = *gain + offset;
            }
            plan.pass = Pass::Verify(offset);
        }
        Ok(Some(NormalizeJob {
            plan,
            render: Box::new(self.job_for(project)),
            gpu: self.gpu.clone(),
        }))
    }
}
