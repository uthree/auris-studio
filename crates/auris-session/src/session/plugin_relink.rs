//! Hosted plugins whose file has gone, found again by the id they were saved with.
//!
//! A document names a hosted plugin twice over: by the id the plugin calls itself
//! (`clap:com.example.synth`) and by the file it was loaded from. The file is the half that goes
//! stale. A plugin's author can rename it or fold several files into one, an installer can retire
//! the old copy, and a project opened on another machine names a path under somebody else's home.
//! The id survives all of those, so a missing file is looked for by the id inside every plugin
//! file installed in the plugin folders.
//!
//! Finding one runs plugin code, because there is no other way to read what a plugin file holds.
//! [`PluginRelinkJob`] therefore does its looking in the isolated worker process the library uses,
//! never in this one, and only among the plugin folders
//! `plugin_trust` already allows a document to load from. What it finds is a
//! plan; [`Session::apply_plugin_relinks`] writes the plan into the document as one undo step, so
//! a repair is an edit that can be taken back and is not saved until somebody saves.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use auris_core::{AssetPath, EffectSlotId, TrackId};

use super::Session;
use crate::history::Edit;
use crate::{PluginDiscoveryJob, PluginFormat, PluginProbeJob, PluginProbeResult, SessionError};

/// Where in the document a hosted plugin sits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub enum PluginSite {
    /// A track's instrument.
    Instrument(TrackId),
    /// An effect slot, on a track or on the master bus when `track` is `None`.
    Effect {
        /// The track whose chain holds it, or `None` for the master bus.
        track: Option<TrackId>,
        /// The slot itself.
        slot: EffectSlotId,
    },
}

/// A hosted plugin whose file is not where the document says it is.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct BrokenPluginLink {
    /// Where the plugin sits.
    pub site: PluginSite,
    /// The plugin's Auris id, such as `clap:com.example.synth`.
    pub plugin_id: String,
    /// The file the document names, as stored.
    pub file: PathBuf,
}

impl BrokenPluginLink {
    /// The missing file's name, read with either separator as
    /// [`MissingAsset::file_name`](crate::MissingAsset::file_name) reads one.
    pub fn file_name(&self) -> String {
        AssetPath::External(self.file.clone())
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.file.display().to_string())
    }
}

/// A broken link and the installed file that offers the same plugin.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct PluginRelink {
    /// Where the plugin sits.
    pub site: PluginSite,
    /// The plugin's Auris id.
    pub plugin_id: String,
    /// The file the document named.
    pub from: PathBuf,
    /// The installed file that holds the same plugin.
    pub to: PathBuf,
}

/// What [`PluginRelinkJob`] found.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct PluginRelinkPlan {
    /// Links with a replacement.
    pub relinks: Vec<PluginRelink>,
    /// Links no installed file could replace.
    pub unresolved: Vec<BrokenPluginLink>,
}

/// Looks for replacements for broken plugin links among the installed plugin files.
///
/// Built on the session thread by [`Session::plugin_relink_job`] and run anywhere else: it holds
/// no reference to the session, and everything it learns comes from worker processes.
#[derive(Clone, Debug)]
pub struct PluginRelinkJob {
    broken: Vec<BrokenPluginLink>,
    extra_paths: Vec<PathBuf>,
}

impl PluginRelinkJob {
    /// The links this job looks for.
    pub fn broken(&self) -> &[BrokenPluginLink] {
        &self.broken
    }

    /// Lists the installed plugin files and asks them, in a worker process each, which plugins
    /// they hold, until every broken link has a replacement or every file has been asked.
    ///
    /// Files are asked in the order `candidate_order` gives, so the copy a link most likely
    /// meant is the one it gets. A file that fails to answer is passed over rather than ending
    /// the search: one broken plugin on the machine must not stop the others being found.
    pub fn run(
        self,
        cancelled: &AtomicBool,
        timeout: Duration,
    ) -> Result<PluginRelinkPlan, SessionError> {
        let deadline = Instant::now() + timeout;
        let installed = PluginDiscoveryJob::new(&self.extra_paths).run(cancelled, timeout)?;
        let mut found: Vec<Option<PathBuf>> = vec![None; self.broken.len()];
        for format in [PluginFormat::Clap, PluginFormat::Vst3] {
            let files = match format {
                PluginFormat::Clap => &installed.clap,
                PluginFormat::Vst3 => &installed.vst3,
            };
            let wanted: Vec<usize> = (0..self.broken.len())
                .filter(|&index| {
                    PluginFormat::from_plugin_id(&self.broken[index].plugin_id) == Some(format)
                })
                .collect();
            let Some(&first) = wanted.first() else {
                continue;
            };
            for file in candidate_order(&self.broken[first].file, files) {
                if wanted.iter().all(|&index| found[index].is_some()) {
                    break;
                }
                let ids = match PluginProbeJob::new(format, file.clone())
                    .run_until(cancelled, deadline)
                {
                    Ok(PluginProbeResult::Clap(plugins)) => {
                        plugins.iter().map(|plugin| plugin.auris_id()).collect()
                    }
                    Ok(PluginProbeResult::Vst3(plugins)) => {
                        plugins.iter().map(|plugin| plugin.auris_id()).collect()
                    }
                    Err(error) if Instant::now() >= deadline => return Err(error),
                    Err(error) => {
                        log::warn!("relinking plugins skipped {}: {error}", file.display());
                        Vec::<String>::new()
                    }
                };
                for &index in &wanted {
                    if found[index].is_none() && ids.contains(&self.broken[index].plugin_id) {
                        found[index] = Some(file.clone());
                    }
                }
            }
        }
        Ok(plan(self.broken, found))
    }
}

/// The order plugin files are asked in, for a link that named `missing`.
///
/// A file with the same name first — the same plugin installed somewhere else, the commonest
/// reason a path stops resolving — then the files in the folder the link named, then the rest.
/// Within each group the order is the discovery order, which is sorted by path, so the same
/// machine always gives the same answer.
pub(crate) fn candidate_order<'a>(missing: &Path, files: &'a [PathBuf]) -> Vec<&'a PathBuf> {
    let name = missing.file_name().map(|name| name.to_ascii_lowercase());
    let folder = missing.parent();
    let rank = |file: &PathBuf| {
        if name.is_some() && file.file_name().map(|n| n.to_ascii_lowercase()) == name {
            0
        } else if folder.is_some() && file.parent() == folder {
            1
        } else {
            2
        }
    };
    let mut ordered: Vec<&PathBuf> = files.iter().collect();
    ordered.sort_by_key(|file| rank(file));
    ordered
}

fn plan(broken: Vec<BrokenPluginLink>, found: Vec<Option<PathBuf>>) -> PluginRelinkPlan {
    let mut plan = PluginRelinkPlan::default();
    for (link, to) in broken.into_iter().zip(found) {
        match to {
            Some(to) => plan.relinks.push(PluginRelink {
                site: link.site,
                plugin_id: link.plugin_id,
                from: link.file,
                to,
            }),
            None => plan.unresolved.push(link),
        }
    }
    plan
}

impl Session {
    /// Every hosted plugin whose file is not on disk, in track order with the master bus last.
    ///
    /// Only a file that is *missing*: a file that is present but no longer holds the plugin can
    /// only be told apart by loading it, which is the graph build's business.
    pub fn broken_plugin_links(&self) -> Vec<BrokenPluginLink> {
        let folder = self.project_folder();
        let missing = |file: &AssetPath| {
            file.resolve(folder)
                .is_none_or(|path| !path.try_exists().unwrap_or(false))
        };
        let mut broken = Vec::new();
        let strips = self
            .project
            .tracks
            .iter()
            .map(|track| (Some(track.id), track))
            .map(|(id, track)| (id, Some(track), &track.mixer))
            .chain([(None, None, &self.project.master)]);
        for (id, track, strip) in strips {
            if let (Some(id), Some(inner)) = (id, track.and_then(|t| t.kind.as_instrument()))
                && let Some(file) = &inner.file
                && missing(file)
            {
                broken.push(BrokenPluginLink {
                    site: PluginSite::Instrument(id),
                    plugin_id: inner.instrument_id.clone(),
                    file: file.as_stored().to_path_buf(),
                });
            }
            for effect in &strip.effects {
                if let Some(file) = &effect.file
                    && missing(file)
                {
                    broken.push(BrokenPluginLink {
                        site: PluginSite::Effect {
                            track: id,
                            slot: effect.id,
                        },
                        plugin_id: effect.effect_id.clone(),
                        file: file.as_stored().to_path_buf(),
                    });
                }
            }
        }
        broken
    }

    /// A job that looks for every broken plugin link's replacement, or `None` when no link is
    /// broken and there is nothing to look for.
    pub fn plugin_relink_job(&self) -> Option<PluginRelinkJob> {
        let broken = self.broken_plugin_links();
        (!broken.is_empty()).then(|| PluginRelinkJob {
            broken,
            extra_paths: self.plugin_trust.extra().to_vec(),
        })
    }

    /// Points each link in `plan` at its replacement, as one undo step.
    ///
    /// A link is changed only if the document still names the same plugin from the same file
    /// and the replacement lies in a plugin folder: the plan was made on another thread, and the
    /// document may have moved on while it was. Returns the links that were changed.
    pub fn apply_plugin_relinks(&mut self, plan: &PluginRelinkPlan) -> Vec<PluginRelink> {
        let applicable: Vec<&PluginRelink> = plan
            .relinks
            .iter()
            .filter(|relink| self.plugin_trust.allows(&relink.to))
            .filter(|relink| {
                self.hosted_file(relink.site, &relink.plugin_id)
                    .is_some_and(|file| file.as_stored() == relink.from)
            })
            .collect();
        if applicable.is_empty() {
            return Vec::new();
        }
        self.record(Edit::RelinkPlugins);
        for relink in &applicable {
            if let Some(file) = self.hosted_file_mut(relink.site) {
                *file = AssetPath::external(&relink.to);
            }
        }
        self.invalidate_graph();
        applicable.into_iter().cloned().collect()
    }

    fn hosted_file(&self, site: PluginSite, plugin_id: &str) -> Option<&AssetPath> {
        match site {
            PluginSite::Instrument(track) => {
                let inner = self.project.track(track)?.kind.as_instrument()?;
                (inner.instrument_id == plugin_id).then_some(inner.file.as_ref())?
            }
            PluginSite::Effect { track, slot } => {
                let strip = match track {
                    Some(track) => &self.project.track(track)?.mixer,
                    None => &self.project.master,
                };
                let effect = strip.effects.iter().find(|effect| effect.id == slot)?;
                (effect.effect_id == plugin_id).then_some(effect.file.as_ref())?
            }
        }
    }

    fn hosted_file_mut(&mut self, site: PluginSite) -> Option<&mut AssetPath> {
        match site {
            PluginSite::Instrument(track) => self
                .project
                .track_mut(track)?
                .kind
                .as_instrument_mut()?
                .file
                .as_mut(),
            PluginSite::Effect { track, slot } => {
                let strip = match track {
                    Some(track) => &mut self.project.track_mut(track)?.mixer,
                    None => &mut self.project.master,
                };
                strip
                    .effects
                    .iter_mut()
                    .find(|effect| effect.id == slot)?
                    .file
                    .as_mut()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SessionOptions;

    fn paths(list: &[&str]) -> Vec<PathBuf> {
        list.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn the_same_name_is_asked_first_then_the_same_folder() {
        let files = paths(&[
            "/a/Other.clap",
            "/b/AmiSynth.clap",
            "/old/Neighbour.clap",
            "/z/amisynthmodular.clap",
        ]);
        let order = candidate_order(Path::new("/old/AmiSynthModular.clap"), &files);
        assert_eq!(
            order,
            [&files[3], &files[2], &files[0], &files[1]],
            "a file of the same name, in any case, then the old folder, then the rest by path"
        );
    }

    /// A session whose first track and master bus each name a plugin in `file`, which does not
    /// exist, as an AmiSynth project saved before Modular moved into `AmiSynth.clap` does.
    fn broken_session(file: &Path) -> (Session, TrackId, EffectSlotId) {
        let mut session = Session::new(SessionOptions::headless()).unwrap();
        let track = session.add_default_instrument_track("Modular").unwrap();
        let id = "clap:com.github.lenqth.amisynth.modular";
        assert!(
            session
                .project
                .set_hosted_instrument(track, id, AssetPath::external(file))
        );
        let slot = session
            .project
            .add_hosted_effect(None, "clap:com.example.reverb", AssetPath::external(file))
            .unwrap();
        (session, track, slot)
    }

    #[test]
    fn missing_files_are_listed_and_a_plan_relinks_them_in_one_undo_step() {
        let temp = tempfile::tempdir().unwrap();
        let gone = temp.path().join("AmiSynthModular.clap");
        let (mut session, track, slot) = broken_session(&gone);

        let broken = session.broken_plugin_links();
        assert_eq!(
            broken.iter().map(|link| link.site).collect::<Vec<_>>(),
            [
                PluginSite::Instrument(track),
                PluginSite::Effect { track: None, slot }
            ]
        );
        assert!(session.plugin_relink_job().is_some());

        // The replacement must lie in a plugin folder for the document to be allowed to load it.
        let folder = temp.path().join("CLAP");
        std::fs::create_dir_all(&folder).unwrap();
        let installed = folder.join("AmiSynth.clap");
        std::fs::write(&installed, b"").unwrap();
        let found = vec![Some(installed.clone()), None];
        let plan = plan(broken, found);
        assert_eq!(plan.unresolved.len(), 1);

        assert!(
            session.apply_plugin_relinks(&plan).is_empty(),
            "a file outside the plugin folders is never written into the document"
        );
        session.set_plugin_paths(std::slice::from_ref(&folder));
        let applied = session.apply_plugin_relinks(&plan);
        assert_eq!(applied.len(), 1);
        assert_eq!(applied[0].to, installed);
        assert_eq!(
            session.broken_plugin_links().len(),
            1,
            "only the effect is still broken"
        );
        assert!(session.is_dirty());

        assert_eq!(session.undo(), Some(Edit::RelinkPlugins));
        assert_eq!(session.broken_plugin_links().len(), 2);
        session.redo();
        assert!(
            session.apply_plugin_relinks(&plan).is_empty(),
            "a link the document no longer names from the old file is left alone"
        );
    }

    #[test]
    fn a_link_whose_plugin_was_replaced_meanwhile_is_left_alone() {
        let temp = tempfile::tempdir().unwrap();
        let gone = temp.path().join("AmiSynthModular.clap");
        let (mut session, track, _) = broken_session(&gone);
        session.set_plugin_paths(&[temp.path().to_path_buf()]);
        let plan = plan(
            session.broken_plugin_links(),
            vec![Some(temp.path().join("AmiSynth.clap")), None],
        );
        session
            .set_track_instrument(track, "auris.physical.piano")
            .unwrap();
        assert!(session.apply_plugin_relinks(&plan).is_empty());
    }
}
