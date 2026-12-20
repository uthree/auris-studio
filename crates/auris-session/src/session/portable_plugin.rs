//! Finds desktop counterparts for the plugin libraries supplied by the Android APK.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use auris_core::asset::AssetPath;
use auris_core::plugin::PluginKind;
use auris_core::project::Project;

use crate::{PluginFormat, PluginProbeJob, PluginProbeResult};

use super::{Session, plugin_trust::PluginTrust};

/// References written by the Android package contain the installed native-library path. It is
/// useful as a naming hint, but its install directory belongs to the original device.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(super) struct PortablePlugin {
    format: PluginFormat,
    package_name: String,
    id: String,
    kind: PluginKind,
}

pub(super) type PortablePluginBindings = HashMap<PortablePlugin, PathBuf>;

impl Session {
    pub(super) fn set_portable_plugin_bindings(&mut self, bindings: PortablePluginBindings) {
        let bindings = Arc::new(bindings);
        self.hosted.set_portable_bindings(Arc::clone(&bindings));
        self.vst3.set_portable_bindings(bindings);
    }

    pub(super) fn refresh_portable_plugins(&mut self) {
        self.set_portable_plugin_bindings(resolve(
            &self.project,
            &self.plugin_trust,
            &AtomicBool::new(false),
        ));
    }
}

pub(super) fn requested_file(
    bindings: &PortablePluginBindings,
    stored: &AssetPath,
    format: PluginFormat,
    id: &str,
    kind: PluginKind,
) -> Option<PathBuf> {
    if let AssetPath::External(file) = stored
        && let Some(key) = PortablePlugin::from_path(file, format, id, kind)
    {
        return bindings.get(&key).cloned();
    }
    stored.resolve_for_automatic_access(None)
}

impl PortablePlugin {
    pub(super) fn from_path(
        file: &Path,
        format: PluginFormat,
        id: &str,
        kind: PluginKind,
    ) -> Option<Self> {
        // Inspect the stored text, not its components on the current platform. In particular,
        // never pass a directory taken from the Android reference to the discovery worker.
        let file = file.to_str()?.strip_prefix("/data/app/")?;
        let (directory, filename) = file.rsplit_once('/')?;
        let (installation, abi) = directory.rsplit_once("/lib/")?;
        if !installation
            .rsplit('/')
            .next()?
            .starts_with("org.auris.studio.gpui-")
            || !matches!(abi, "arm64" | "x86_64")
        {
            return None;
        }
        let prefix = match format {
            PluginFormat::Clap => "libauris_clap_",
            PluginFormat::Vst3 => "libauris_vst3_",
        };
        let package_name = filename.strip_prefix(prefix)?.strip_suffix(".so")?;
        if package_name.is_empty()
            || !package_name
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
        {
            return None;
        }
        let id = match format {
            PluginFormat::Clap => id.to_owned(),
            PluginFormat::Vst3
                if id.len() == 32 && id.bytes().all(|byte| byte.is_ascii_hexdigit()) =>
            {
                id.to_ascii_uppercase()
            }
            PluginFormat::Vst3 => return None,
        };
        Some(Self {
            format,
            package_name: package_name.to_owned(),
            id,
            kind,
        })
    }
}

pub(super) fn resolve(
    project: &Project,
    trust: &PluginTrust,
    cancelled: &AtomicBool,
) -> PortablePluginBindings {
    if cfg!(target_os = "android") || cancelled.load(Ordering::Relaxed) {
        return PortablePluginBindings::new();
    }
    let instruments = project.tracks.iter().filter_map(|track| {
        let instrument = track.kind.as_instrument()?;
        Some((
            &instrument.instrument_id,
            instrument.file.as_ref()?,
            PluginKind::Instrument,
        ))
    });
    let effects = std::iter::once(&project.master)
        .chain(project.tracks.iter().map(|track| &track.mixer))
        .flat_map(|strip| &strip.effects)
        .filter_map(|slot| Some((&slot.effect_id, slot.file.as_ref()?, PluginKind::Effect)));
    let wanted: HashSet<_> = instruments
        .chain(effects)
        .filter_map(|(id, file, kind)| {
            let AssetPath::External(file) = file else {
                return None;
            };
            let (format, id) = match PluginFormat::from_plugin_id(id)? {
                PluginFormat::Clap => (PluginFormat::Clap, id.strip_prefix(auris_clap::ID_PREFIX)?),
                PluginFormat::Vst3 => (PluginFormat::Vst3, id.strip_prefix(auris_vst3::ID_PREFIX)?),
            };
            PortablePlugin::from_path(file, format, id, kind)
        })
        .collect();

    [PluginFormat::Clap, PluginFormat::Vst3]
        .into_iter()
        .flat_map(|format| {
            let keys = wanted
                .iter()
                .filter(|key| key.format == format)
                .cloned()
                .collect();
            resolve_format(format, keys, trust, cancelled)
        })
        .collect()
}

fn resolve_format(
    format: PluginFormat,
    wanted: HashSet<PortablePlugin>,
    trust: &PluginTrust,
    cancelled: &AtomicBool,
) -> PortablePluginBindings {
    if wanted.is_empty() || cancelled.load(Ordering::Relaxed) {
        return PortablePluginBindings::new();
    }

    let (paths, _) = match format {
        PluginFormat::Clap => super::plugin_discovery::scan_clap_files(trust.extra()),
        PluginFormat::Vst3 => super::plugin_discovery::scan_vst3_files(trust.extra()),
    };
    let mut seen = BTreeSet::new();
    let candidates: Vec<_> = paths
        .into_iter()
        .filter_map(|file| {
            let stem = package_name(file.file_stem()?.to_str()?);
            let canonical = file.canonicalize().ok()?;
            (trust.allows(&canonical) && seen.insert(canonical)).then_some((stem, file))
        })
        .collect();
    let deadline = Instant::now() + Duration::from_secs(15);
    resolve_candidates(wanted, &candidates, |file| {
        if cancelled.load(Ordering::Relaxed) || Instant::now() >= deadline {
            return Vec::new();
        }
        match PluginProbeJob::new(format, file.to_owned()).run_until(cancelled, deadline) {
            Ok(PluginProbeResult::Clap(plugins)) => plugins
                .into_iter()
                .map(|plugin| (plugin.clap_id, plugin.kind))
                .collect(),
            Ok(PluginProbeResult::Vst3(plugins)) => plugins
                .into_iter()
                .map(|plugin| (plugin.class_id.to_ascii_uppercase(), plugin.kind))
                .collect(),
            Err(_) => Vec::new(),
        }
    })
}

/// Mirrors the Android packager's library filename normalization.
fn package_name(stem: &str) -> String {
    stem.to_lowercase()
        .chars()
        .map(|ch| {
            if ch.is_ascii_lowercase() || ch.is_ascii_digit() {
                ch
            } else {
                '_'
            }
        })
        .collect()
}

fn resolve_candidates(
    mut wanted: HashSet<PortablePlugin>,
    candidates: &[(String, PathBuf)],
    mut probe: impl FnMut(&Path) -> Vec<(String, PluginKind)>,
) -> PortablePluginBindings {
    // Identify the directly corresponding library first. Different file names on a different OS
    // are fine as long as inspection of the installed copies finds a unique exact id and kind.
    let packages: HashSet<_> = wanted.iter().map(|key| key.package_name.clone()).collect();
    let (named, other): (Vec<_>, Vec<_>) = candidates
        .iter()
        .partition(|(name, _)| packages.contains(name));
    let named: Vec<_> = named
        .into_iter()
        .map(|(name, file)| (name, file, probe(file)))
        .collect();
    let mut hits = HashMap::new();
    for (name, file, plugins) in &named {
        for key in &wanted {
            if key.package_name == **name {
                record_match(&mut hits, key, file, plugins);
            }
        }
    }
    // A duplicate exact match is ambiguous and must not be replaced by a guess from another name.
    wanted.retain(|key| !hits.contains_key(key));
    if !wanted.is_empty() {
        for (_, file, plugins) in &named {
            for key in &wanted {
                record_match(&mut hits, key, file, plugins);
            }
        }
        for (_, file) in other {
            let plugins = probe(file);
            for key in &wanted {
                record_match(&mut hits, key, file, &plugins);
            }
        }
    }
    hits.into_iter()
        .filter_map(|(key, file)| Some((key, file?)))
        .collect()
}

fn record_match(
    hits: &mut HashMap<PortablePlugin, Option<PathBuf>>,
    key: &PortablePlugin,
    file: &Path,
    plugins: &[(String, PluginKind)],
) {
    if plugins
        .iter()
        .any(|(id, kind)| *id == key.id && *kind == key.kind)
    {
        hits.entry(key.clone())
            .and_modify(|known| *known = None)
            .or_insert_with(|| Some(file.to_owned()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANDROID: &str =
        "/data/app/~~random/org.auris.studio.gpui-random/lib/arm64/libauris_clap_test_bank.so";

    fn key(id: &str, kind: PluginKind) -> PortablePlugin {
        PortablePlugin::from_path(Path::new(ANDROID), PluginFormat::Clap, id, kind).unwrap()
    }

    #[test]
    fn recognizes_packaged_paths_without_treating_other_paths_as_discovery_requests() {
        assert_eq!(
            key("test.effect", PluginKind::Effect).package_name,
            "test_bank"
        );
        for path in [
            "/tmp/libauris_clap_test_bank.so",
            "/data/app/other.app-test/lib/arm64/libauris_clap_test_bank.so",
            "/data/app/org.auris.studio.gpui-test/lib/arm64/regular.so",
            r"\\some-host\libauris_clap_test_bank.so",
        ] {
            assert!(
                PortablePlugin::from_path(
                    Path::new(path),
                    PluginFormat::Clap,
                    "test.effect",
                    PluginKind::Effect
                )
                .is_none()
            );
        }
    }

    #[test]
    fn a_named_candidate_wins_and_a_renamed_library_must_match_both_id_and_kind() {
        let voice = key("test.instrument", PluginKind::Instrument);
        let effect = key("test.effect", PluginKind::Effect);
        let files = [
            (package_name("Test Bank"), PathBuf::from("Test Bank.clap")),
            ("different".into(), PathBuf::from("Different.clap")),
            ("other".into(), PathBuf::from("Other.clap")),
        ];
        let bindings = resolve_candidates([voice.clone(), effect.clone()].into(), &files, |path| {
            if path == files[0].1 {
                vec![
                    (voice.id.clone(), voice.kind),
                    (effect.id.clone(), voice.kind),
                ]
            } else if path == files[1].1 {
                vec![(effect.id.clone(), effect.kind)]
            } else {
                vec![(voice.id.clone(), voice.kind)]
            }
        });
        assert_eq!(bindings[&voice], files[0].1);
        assert_eq!(bindings[&effect], files[1].1);
    }

    #[test]
    fn duplicate_desktop_copies_cannot_take_over_the_same_slot() {
        let effect = key("test.effect", PluginKind::Effect);
        let files = [
            ("test_bank".into(), PathBuf::from("First/Test Bank.clap")),
            ("test_bank".into(), PathBuf::from("Second/Test Bank.clap")),
        ];
        let bindings = resolve_candidates([effect.clone()].into(), &files, |_| {
            vec![(effect.id.clone(), effect.kind)]
        });
        assert!(bindings.is_empty());
    }

    #[test]
    fn a_packaged_vst3_uses_the_matching_class_and_never_the_android_install_path() {
        let android = ANDROID.replace("libauris_clap_", "libauris_vst3_");
        let stored = AssetPath::external(android);
        let id = "6e33225254224a00aa69301af318797d";
        let kind = PluginKind::Effect;
        let key = PortablePlugin::from_path(stored.as_stored(), PluginFormat::Vst3, id, kind)
            .expect("an Android-installed VST3 class");
        assert_eq!(key.id, id.to_ascii_uppercase());
        assert!(
            PortablePlugin::from_path(stored.as_stored(), PluginFormat::Clap, id, kind).is_none()
        );
        assert!(
            PortablePlugin::from_path(stored.as_stored(), PluginFormat::Vst3, "arbitrary-id", kind)
                .is_none()
        );

        let file = PathBuf::from("Installed/Another name.vst3");
        let bindings = resolve_candidates(
            [key.clone()].into(),
            &[("another_name".into(), file.clone())],
            |_| {
                vec![
                    (key.id.clone(), PluginKind::Instrument),
                    (key.id.clone(), kind),
                ]
            },
        );
        assert_eq!(
            requested_file(&bindings, &stored, PluginFormat::Vst3, id, kind),
            Some(file)
        );
        assert_eq!(
            requested_file(
                &bindings,
                &stored,
                PluginFormat::Vst3,
                id,
                PluginKind::Instrument
            ),
            None
        );
        assert_eq!(
            requested_file(
                &PortablePluginBindings::new(),
                &stored,
                PluginFormat::Vst3,
                id,
                kind
            ),
            None
        );
    }
}
