//! Finds desktop counterparts for the CLAP libraries supplied by the Android APK.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use auris_core::asset::AssetPath;
use auris_core::plugin::PluginKind;
use auris_core::project::Project;

use crate::{PluginFormat, PluginProbeJob, PluginProbeResult};

use super::plugin_trust::PluginTrust;

/// References written by the Android package contain the installed native-library path. It is
/// useful as a naming hint, but its install directory belongs to the original device.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(super) struct PortableClap {
    package_name: String,
    id: String,
    kind: PluginKind,
}

pub(super) type PortableClapBindings = HashMap<PortableClap, PathBuf>;

impl PortableClap {
    pub(super) fn from_path(file: &Path, id: &str, kind: PluginKind) -> Option<Self> {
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
        let package_name = filename
            .strip_prefix("libauris_clap_")?
            .strip_suffix(".so")?;
        if package_name.is_empty()
            || !package_name
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
        {
            return None;
        }
        Some(Self {
            package_name: package_name.to_owned(),
            id: id.to_owned(),
            kind,
        })
    }
}

pub(super) fn resolve(
    project: &Project,
    trust: &PluginTrust,
    cancelled: &AtomicBool,
) -> PortableClapBindings {
    if cfg!(target_os = "android") || cancelled.load(Ordering::Relaxed) {
        return PortableClapBindings::new();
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
            PortableClap::from_path(file, id.strip_prefix(auris_clap::ID_PREFIX)?, kind)
        })
        .collect();
    if wanted.is_empty() {
        return PortableClapBindings::new();
    }

    let (paths, _) = super::plugin_discovery::scan_clap_files(trust.extra());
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
        let result =
            PluginProbeJob::new(PluginFormat::Clap, file.to_owned()).run_until(cancelled, deadline);
        let Ok(PluginProbeResult::Clap(plugins)) = result else {
            return Vec::new();
        };
        plugins
            .into_iter()
            .map(|plugin| (plugin.clap_id, plugin.kind))
            .collect()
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
    mut wanted: HashSet<PortableClap>,
    candidates: &[(String, PathBuf)],
    mut probe: impl FnMut(&Path) -> Vec<(String, PluginKind)>,
) -> PortableClapBindings {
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
    hits: &mut HashMap<PortableClap, Option<PathBuf>>,
    key: &PortableClap,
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

    fn key(id: &str, kind: PluginKind) -> PortableClap {
        PortableClap::from_path(Path::new(ANDROID), id, kind).unwrap()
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
                PortableClap::from_path(Path::new(path), "test.effect", PluginKind::Effect)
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
}
