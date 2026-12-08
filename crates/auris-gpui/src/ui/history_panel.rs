//! The history panel: the song's versions on disk and the edits Undo walked back from.
//!
//! Undo answers "what did I just do"; this answers "what did the song sound like before" — before
//! the agent's request, at yesterday's save, at the take somebody named. Both kinds of past are
//! listed here because a person does not think of them as two systems: the edits an Undo left
//! behind sit at the top, since they are the newest, and the versions below them, newest first.
//!
//! Choosing a version shows what has changed since, in tracks, clips, notes and bars, and offers
//! to restore it. Restoring is one ordinary edit, so Undo takes it back — the panel needs no
//! confirmation for a step that is never final.
//!
//! The session owns the history and writes it on a thread of its own; the panel keeps a copy of
//! the list and reads it again only when the session says it has queued another version or the
//! project has moved, so drawing the panel never reads the disk.

use std::path::PathBuf;

use auris_i18n::{Key, Language};
use auris_session::diff::{Bars, Counts, Presence, ProjectDiff, TimelineMap, TrackChange};
use auris_session::versions::{Author, Reason, Summary, Version};
use gpui::{AnyElement, Context, IntoElement, SharedString, Window, div, prelude::*};

use crate::app::AurisApp;
use crate::dock::Panel;
use crate::theme::Metrics;
use crate::ui::scrollbars::ScrollPanel;
use crate::ui::widgets::{ButtonState, ButtonStyle, button, button_with_content};

/// What the panel remembers between frames.
#[derive(Default)]
pub(crate) struct HistoryPanel {
    /// The versions as last read, newest first.
    versions: Vec<Version>,
    /// The folder and the session's version count the list was read at.
    read_at: Option<(Option<PathBuf>, u64)>,
    /// Why the list could not be read, when it could not.
    error: Option<String>,
    /// The version whose changes are shown, by id.
    selected: Option<u64>,
    /// The comparison of the selected version with the song, and the document revision it was
    /// made at; a newer edit makes it stale.
    comparison: Option<Comparison>,
}

struct Comparison {
    version: u64,
    revision: u64,
    outcome: Result<ProjectDiff, String>,
}

impl HistoryPanel {
    /// Forgets the selection and the comparison, as when another project is shown.
    fn clear_selection(&mut self) {
        self.selected = None;
        self.comparison = None;
    }
}

impl AurisApp {
    /// Reads the version list again if the session has kept a version since, or the project
    /// is somewhere else.
    fn refresh_history(&mut self) {
        let at = (
            self.session
                .project_folder()
                .map(std::path::Path::to_path_buf),
            self.session.versions_generation(),
        );
        if self.history.read_at.as_ref() == Some(&at) {
            return;
        }
        // Another project's versions share their ids with this one's. The first read has
        // nothing to compare with, and a version named before the panel was ever drawn stays
        // chosen.
        if self
            .history
            .read_at
            .as_ref()
            .is_some_and(|(folder, _)| *folder != at.0)
        {
            self.history.clear_selection();
        }
        match self.session.versions() {
            Ok(mut versions) => {
                versions.reverse();
                self.history.versions = versions;
                self.history.error = None;
            }
            // A song never saved has no folder to keep versions in: an empty list, not a fault.
            Err(auris_session::SessionError::NoPath) => {
                self.history.versions.clear();
                self.history.error = None;
            }
            Err(error) => {
                self.history.versions.clear();
                self.history.error = Some(error.to_string());
            }
        }
        if self
            .history
            .selected
            .is_some_and(|id| !self.history.versions.iter().any(|v| v.id == id))
        {
            self.history.clear_selection();
        }
        self.history.read_at = Some(at);
    }

    /// Compares the selected version with the song, unless the comparison is already current.
    fn refresh_comparison(&mut self) {
        let Some(id) = self.history.selected else {
            return;
        };
        let revision = self.session.revision();
        if self
            .history
            .comparison
            .as_ref()
            .is_some_and(|c| c.version == id && c.revision == revision)
        {
            return;
        }
        let Some(version) = self.history.versions.iter().find(|v| v.id == id) else {
            return;
        };
        let outcome = self
            .session
            .compare_versions(&version.reference(), None)
            .map_err(|error| error.to_string());
        self.history.comparison = Some(Comparison {
            version: id,
            revision,
            outcome,
        });
    }

    /// Shows or hides the changes since one version.
    fn select_version(&mut self, id: u64) {
        if self.history.selected == Some(id) {
            self.history.clear_selection();
        } else {
            self.history.selected = Some(id);
            self.history.comparison = None;
        }
    }

    /// What the window does after the document was replaced whole, as after a reload.
    fn after_history_restore(&mut self, missing: &[auris_session::MissingAsset]) {
        self.reset_drum_analysis();
        self.resync_selection();
        self.cancel_auto_sing();
        self.invalidate_sung_previews();
        self.show_missing_notice(missing);
    }

    /// Restores a version as one undoable edit.
    pub(crate) fn restore_history_version(&mut self, reference: &str) {
        match self.session.restore_version(reference) {
            Ok(missing) => {
                self.after_history_restore(&missing);
                self.set_status(self.t(Key::HistoryRestored).replace("{version}", reference));
            }
            Err(error) => self.set_failed_status(self.failure(Key::HistoryRestore, &error)),
        }
    }

    /// Returns to the edits an Undo walked back from.
    fn restore_history_branch(&mut self, id: u64) {
        if self.session.restore_undo_branch(id) {
            self.after_history_restore(&[]);
            self.set_status(self.t(Key::HistoryBranchRestored));
        }
    }

    /// Hears a version in the song's place, or, when it is the one playing, the song again.
    fn toggle_audition(&mut self, reference: &str) {
        if self.session.audition() == Some(reference) {
            self.session.end_audition();
            self.set_status(self.t(Key::HistoryHearingSong));
            return;
        }
        match self.session.audition_version(reference) {
            Ok(0) => self.set_status(self.t(Key::HistoryHearing).replace("{version}", reference)),
            Ok(missing) => self.set_status(
                self.t(Key::HistoryHearingMissing)
                    .replace("{version}", reference)
                    .replace("{n}", &missing.to_string()),
            ),
            Err(error) => self.set_failed_status(self.failure(Key::HistoryListen, &error)),
        }
    }

    /// Goes back to the song when nothing on screen says a version is playing instead.
    ///
    /// The panel's banner is the only sign of it, so hiding the panel ends the audition rather
    /// than leaving the window sounding unlike what it shows.
    pub(crate) fn end_unseen_audition(&mut self) {
        let shown = self.panels.is_open(Panel::History) || self.panels.is_detached(Panel::History);
        if !shown && self.session.audition().is_some() {
            self.session.end_audition();
        }
    }

    /// Asks for a name to keep the current song under.
    pub(crate) fn prompt_to_name_version(&mut self) {
        self.open_prompt(crate::ui::prompt::Prompt::new(
            self.t(Key::HistoryNameVersion),
            crate::ui::prompt::PromptTarget::VersionName,
            "",
        ));
    }

    /// Keeps the current song under `name`, from the prompt.
    pub(crate) fn name_version(&mut self, name: &str) -> Result<(), auris_session::SessionError> {
        let version = self.session.name_version(name.trim())?;
        self.history.selected = Some(version.id);
        self.history.comparison = None;
        Ok(())
    }

    /// Renders the history panel.
    pub(crate) fn render_history(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        self.refresh_history();
        self.refresh_comparison();
        let theme = self.theme.clone();
        let language = self.language();

        let branches = self.session.undo_branches();
        let branch_rows: Vec<AnyElement> = branches
            .iter()
            .map(|branch| {
                let id = branch.id;
                let label = branch_label(
                    branch.steps,
                    self.t(crate::i18n::edit_key(branch.last_edit)),
                    branch.agent,
                    language,
                );
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .text_xs()
                    .debug_selector(move || format!("history-branch-{id}"))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(theme.text)
                            .child(label),
                    )
                    .child(
                        button(
                            ("history-branch-restore", id as usize),
                            self.t(Key::HistoryRestore),
                            ButtonStyle::Normal,
                            false,
                            theme.accent,
                            &theme,
                            cx.listener(move |this, _, _, cx| {
                                this.restore_history_branch(id);
                                cx.notify();
                            }),
                        )
                        .debug_selector(move || format!("history-branch-restore-{id}")),
                    )
                    .into_any_element()
            })
            .collect();

        let version_rows: Vec<AnyElement> = self
            .history
            .versions
            .iter()
            .map(|version| self.version_row(version, language, cx))
            .collect();
        let empty = version_rows.is_empty() && branch_rows.is_empty();
        let error = self.history.error.clone();
        let hearing = self.session.audition().map(str::to_owned);

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .bg(theme.surface_sunken)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .h(Metrics::PANEL_HEADER_HEIGHT)
                    .px_2()
                    .bg(theme.surface_raised)
                    .border_b_1()
                    .border_color(theme.border)
                    .text_xs()
                    .child(div().flex_1().min_w_0())
                    .child(button(
                        "history-name-version",
                        self.t(Key::HistoryNameVersion),
                        ButtonStyle::Normal,
                        false,
                        theme.accent,
                        &theme,
                        cx.listener(|this, _, _, cx| {
                            this.prompt_to_name_version();
                            cx.notify();
                        }),
                    )),
            )
            .when_some(hearing, |this, hearing| {
                this.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_2()
                        .py_1()
                        .bg(theme.surface_raised)
                        .border_b_1()
                        .border_color(theme.border)
                        .text_xs()
                        .debug_selector(|| "history-hearing".to_owned())
                        .child(
                            div().flex_1().min_w_0().text_color(theme.accent).child(
                                self.t(Key::HistoryHearingBanner)
                                    .replace("{version}", &hearing),
                            ),
                        )
                        .child(
                            button(
                                "history-hear-song",
                                self.t(Key::HistoryHearSong),
                                ButtonStyle::Normal,
                                false,
                                theme.accent,
                                &theme,
                                cx.listener(|this, _, _, cx| {
                                    this.session.end_audition();
                                    cx.notify();
                                }),
                            )
                            .debug_selector(|| "history-hear-song".to_owned()),
                        ),
                )
            })
            .child(
                self.scrolling(
                    ScrollPanel::History,
                    div()
                        .id("history-rows")
                        .debug_selector(|| "history-rows".to_owned())
                        .flex()
                        .flex_col()
                        .p_1()
                        .gap_1()
                        .overflow_y_scroll()
                        .when(!branch_rows.is_empty(), |this| {
                            this.child(section_label(self.t(Key::HistoryUndone), &theme))
                                .children(branch_rows)
                        })
                        .when(!version_rows.is_empty(), |this| {
                            this.child(section_label(self.t(Key::HistoryVersions), &theme))
                                .children(version_rows)
                        })
                        .when_some(error, |this, error| {
                            this.child(
                                div().p_2().text_xs().text_color(theme.danger).child(
                                    self.t(Key::HistoryUnreadable).replace("{error}", &error),
                                ),
                            )
                        })
                        .when(empty, |this| {
                            this.child(
                                div()
                                    .p_2()
                                    .text_xs()
                                    .text_color(theme.text_faint)
                                    .child(self.t(Key::HistoryEmpty)),
                            )
                        }),
                    cx,
                ),
            )
    }

    /// One version: what it is and when, and, when chosen, what has changed since.
    fn version_row(
        &self,
        version: &Version,
        language: Language,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.theme.clone();
        let id = version.id;
        let selected = self.history.selected == Some(id);
        let title = version_title(version, language);
        let when =
            crate::ui::agent_chat::relative_time(version.time.saturating_mul(1000), language);
        let detail = [
            Some(author_label(&version.author, language).to_owned()),
            summary_line(&version.summary, language),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
        let note = version.note.clone();
        let content = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap_0p5()
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap_2()
                    .min_w_0()
                    .child(div().flex_1().min_w_0().truncate().child(title))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_color(theme.text_muted)
                            .child(when),
                    ),
            )
            .child(div().truncate().text_color(theme.text_muted).child(detail))
            .when_some(note, |this, note| {
                this.child(
                    div()
                        .truncate()
                        .text_color(theme.text_faint)
                        .child(format!("“{note}”")),
                )
            });
        let row = button_with_content(
            ("history-version", id as usize),
            content,
            ButtonStyle::Ghost,
            ButtonState::Enabled(selected.into()),
            theme.surface_raised,
            &theme,
            cx.listener(move |this, _, _, cx| {
                this.select_version(id);
                cx.notify();
            }),
        )
        .w_full()
        // The helper sizes a button to one line of controls; this one holds two or three lines
        // of text, which would otherwise spill out over the section label above it.
        .h_auto()
        .min_h(theme.atelier.density.control_sm)
        .py_1()
        .justify_start()
        .text_xs()
        .debug_selector(move || format!("history-version-{id}"));

        let comparison = self
            .history
            .comparison
            .as_ref()
            .filter(|comparison| selected && comparison.version == id);
        div()
            .flex()
            .flex_col()
            .child(row)
            .when_some(comparison, |this, comparison| {
                let reference = version.reference();
                let lines: Vec<SharedString> = match &comparison.outcome {
                    Ok(diff) if diff.is_empty() => vec![self.t(Key::HistoryIdentical).into()],
                    Ok(diff) => change_lines(diff, language)
                        .into_iter()
                        .map(SharedString::from)
                        .collect(),
                    Err(error) => vec![
                        self.t(Key::HistoryUnreadable)
                            .replace("{error}", error)
                            .into(),
                    ],
                };
                let failed = comparison.outcome.is_err();
                let hearing = self.session.audition() == Some(reference.as_str());
                let listen = reference.clone();
                this.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .px_2()
                        .pb_2()
                        .text_xs()
                        .debug_selector(move || format!("history-changes-{id}"))
                        .child(
                            div()
                                .text_color(theme.text_muted)
                                .child(self.t(Key::HistoryChangesSince)),
                        )
                        .children(lines.into_iter().map(|line| {
                            div()
                                .text_color(if failed { theme.danger } else { theme.text })
                                .child(line)
                        }))
                        .child(
                            div()
                                .flex()
                                .gap_2()
                                .child(
                                    button(
                                        ("history-restore", id as usize),
                                        self.t(Key::HistoryRestore),
                                        ButtonStyle::Normal,
                                        false,
                                        theme.accent,
                                        &theme,
                                        cx.listener(move |this, _, _, cx| {
                                            this.restore_history_version(&reference);
                                            cx.notify();
                                        }),
                                    )
                                    .debug_selector(move || format!("history-restore-{id}")),
                                )
                                // Latched while this version plays in the song's place, so
                                // pressing it again is the B in A/B.
                                .child(
                                    button(
                                        ("history-listen", id as usize),
                                        self.t(Key::HistoryListen),
                                        ButtonStyle::Normal,
                                        hearing,
                                        theme.accent,
                                        &theme,
                                        cx.listener(move |this, _, _, cx| {
                                            this.toggle_audition(&listen);
                                            cx.notify();
                                        }),
                                    )
                                    .debug_selector(move || format!("history-listen-{id}")),
                                ),
                        ),
                )
            })
            .into_any_element()
    }
}

fn section_label(text: &str, theme: &crate::theme::Theme) -> AnyElement {
    div()
        .px_2()
        .pt_1()
        .text_xs()
        .text_color(theme.text_muted)
        .child(text.to_owned())
        .into_any_element()
}

/// What a version is called in the list: its name, or why it was kept.
fn version_title(version: &Version, language: Language) -> String {
    if let Some(name) = &version.name {
        return name.clone();
    }
    match version.reason {
        Reason::Save => Key::HistoryReasonSave,
        Reason::Baseline => Key::HistoryReasonBaseline,
        Reason::BeforeAgent => Key::HistoryReasonBeforeAgent,
        Reason::Agent => Key::HistoryReasonAgent,
        Reason::Named => Key::HistoryReasonNamed,
    }
    .get(language)
    .to_owned()
}

/// Who made a version's change.
fn author_label(author: &Author, language: Language) -> &'static str {
    match author {
        Author::Person => Key::HistoryAuthorPerson,
        Author::Agent => Key::HistoryAuthorAgent,
        Author::Tool => Key::HistoryAuthorTool,
    }
    .get(language)
}

/// A row for the edits an Undo walked back from.
fn branch_label(steps: usize, last_edit: &str, agent: bool, language: Language) -> String {
    let key = if agent {
        Key::HistoryUndoneAgent
    } else {
        Key::HistoryUndoneSteps
    };
    key.get(language)
        .replace("{n}", &steps.to_string())
        .replace("{edit}", last_edit)
}

/// `+2 −1 ~3`, leaving out what is zero; `None` when everything is.
fn counts(counts: &Counts) -> Option<String> {
    let parts: Vec<String> = [
        (counts.added, '+'),
        (counts.removed, '−'),
        (counts.changed, '~'),
    ]
    .into_iter()
    .filter(|(count, _)| *count > 0)
    .map(|(count, sign)| format!("{sign}{count}"))
    .collect();
    (!parts.is_empty()).then(|| parts.join(" "))
}

/// How much a version changed from the one before it, in one line.
fn summary_line(summary: &Summary, language: Language) -> Option<String> {
    let mut parts: Vec<String> = [
        (Key::HistoryTracks, &summary.tracks),
        (Key::HistoryClips, &summary.clips),
        (Key::HistoryNotes, &summary.notes),
    ]
    .into_iter()
    .filter_map(|(key, value)| {
        counts(value).map(|counts| format!("{} {counts}", key.get(language)))
    })
    .collect();
    if summary.timeline > 0 {
        parts.push(format!(
            "{} ~{}",
            Key::HistoryTimeline.get(language),
            summary.timeline
        ));
    }
    if summary.automation > 0 {
        parts.push(format!(
            "{} ~{}",
            Key::HistoryAutomation.get(language),
            summary.automation
        ));
    }
    if !summary.settings.is_empty() {
        parts.push(format!(
            "{} ~{}",
            Key::HistoryOther.get(language),
            summary.settings.len()
        ));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// `bars 5–8`, or `bar 5`.
fn bars(bars: Bars, language: Language) -> String {
    if bars.first == bars.last {
        Key::HistoryBar
            .get(language)
            .replace("{bar}", &bars.first.to_string())
    } else {
        Key::HistoryBars
            .get(language)
            .replace("{first}", &bars.first.to_string())
            .replace("{last}", &bars.last.to_string())
    }
}

fn presence(change: Presence, language: Language) -> &'static str {
    match change {
        Presence::Added => Key::HistoryAdded,
        Presence::Removed => Key::HistoryRemoved,
        Presence::Changed => Key::HistoryChanged,
    }
    .get(language)
}

fn timeline_map(map: TimelineMap, language: Language) -> &'static str {
    match map {
        TimelineMap::Tempo => Key::HistoryTempo,
        TimelineMap::Signature => Key::HistorySignature,
        TimelineMap::Key => Key::HistoryKey,
        TimelineMap::Chord => Key::HistoryChords,
        TimelineMap::Section => Key::HistorySections,
        TimelineMap::Lyric => Key::HistoryLyrics,
    }
    .get(language)
}

/// One line for a track: what happened to it and, for an edit, to its clips and notes.
fn track_line(track: &TrackChange, language: Language) -> String {
    let mut parts = vec![presence(track.change, language).to_owned()];
    if track.change == Presence::Changed {
        if let Some(from) = &track.renamed_from {
            parts.push(
                Key::HistoryRenamedFrom
                    .get(language)
                    .replace("{name}", from),
            );
        }
        if track.position.is_some() {
            parts.push(Key::HistoryMoved.get(language).to_owned());
        }
        let mut clips = Counts::default();
        let mut notes = Counts::default();
        let mut span: Option<Bars> = None;
        for clip in &track.clips {
            match clip.change {
                Presence::Added => clips.added += 1,
                Presence::Removed => clips.removed += 1,
                Presence::Changed => clips.changed += 1,
            }
            if let Some(changed) = clip.notes {
                notes.added += changed.added;
                notes.removed += changed.removed;
                notes.changed += changed.changed;
            }
            if let Some(bars) = clip.bars {
                span = Some(match span {
                    Some(span) => Bars {
                        first: span.first.min(bars.first),
                        last: span.last.max(bars.last),
                    },
                    None => bars,
                });
            }
        }
        if let Some(clips) = counts(&clips) {
            parts.push(format!("{} {clips}", Key::HistoryClips.get(language)));
        }
        if let Some(notes) = counts(&notes) {
            parts.push(format!("{} {notes}", Key::HistoryNotes.get(language)));
        }
        if let Some(span) = span {
            parts.push(bars(span, language));
        }
        if !track.fields.is_empty() || track.kind.is_some() {
            parts.push(Key::HistorySettings.get(language).to_owned());
        }
    }
    format!("{}: {}", track.name, parts.join(", "))
}

/// The changes since a version, one line each: tracks first, then the song's maps, then the
/// rest.
fn change_lines(diff: &ProjectDiff, language: Language) -> Vec<String> {
    let mut lines: Vec<String> = diff
        .tracks
        .iter()
        .map(|track| track_line(track, language))
        .collect();
    for change in &diff.timeline {
        lines.push(format!(
            "{}: {}, {}",
            timeline_map(change.map, language),
            Key::HistoryChanged.get(language),
            bars(change.bars, language)
        ));
    }
    if !diff.automation.is_empty() {
        lines.push(format!(
            "{}: {} ~{}",
            Key::HistoryAutomation.get(language),
            Key::HistoryLanes.get(language),
            diff.automation.len()
        ));
    }
    if !diff.settings.is_empty() {
        lines.push(format!(
            "{}: {}",
            Key::HistoryOther.get(language),
            diff.settings.join(", ")
        ));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_leave_out_what_did_not_happen() {
        let c = |added, removed, changed| Counts {
            added,
            removed,
            changed,
        };
        assert_eq!(counts(&c(0, 0, 0)), None);
        assert_eq!(counts(&c(2, 0, 3)).as_deref(), Some("+2 ~3"));
        assert_eq!(counts(&c(0, 1, 0)).as_deref(), Some("−1"));
    }

    #[test]
    fn a_summary_names_only_what_changed() {
        let summary = Summary {
            notes: Counts {
                added: 12,
                removed: 4,
                changed: 0,
            },
            timeline: 1,
            ..Summary::default()
        };
        assert_eq!(
            summary_line(&summary, Language::English).as_deref(),
            Some("Notes +12 −4 · Timeline ~1")
        );
        assert_eq!(summary_line(&Summary::default(), Language::English), None);
    }

    #[test]
    fn a_single_bar_is_not_a_range() {
        assert_eq!(bars(Bars { first: 5, last: 5 }, Language::English), "bar 5");
        assert_eq!(
            bars(Bars { first: 5, last: 8 }, Language::English),
            "bars 5–8"
        );
    }

    #[test]
    fn the_changes_since_a_version_read_in_the_songs_terms() {
        use auris_session::prelude::{Project, TempoMap};
        let mut before = Project::default();
        let piano = before.add_bus_track("Piano");
        let mut after = before.clone();
        after.add_bus_track("Strings");
        after.track_mut(piano).unwrap().name = "Keys".into();
        after.tempo_map = TempoMap::constant(90.0);
        let lines = change_lines(
            &auris_session::diff::diff_projects(&before, &after),
            Language::English,
        );
        assert!(
            lines.contains(&"Keys: changed, renamed from Piano".to_owned()),
            "{lines:?}"
        );
        assert!(lines.contains(&"Strings: added".to_owned()), "{lines:?}");
        assert!(
            lines.iter().any(|line| line.starts_with("Tempo: changed")),
            "{lines:?}"
        );
    }

    #[test]
    fn a_version_without_a_name_is_called_by_why_it_was_kept() {
        let mut version: Version = serde_json::from_value(serde_json::json!({
            "id": 3, "time": 0, "author": {"kind": "agent"}, "reason": "agent",
            "summary": {"tracks": {"added": 0, "removed": 0, "changed": 0},
                        "clips": {"added": 0, "removed": 0, "changed": 0},
                        "notes": {"added": 0, "removed": 0, "changed": 0}},
            "manifest": {"rest": "", "tracks": []}
        }))
        .unwrap();
        assert_eq!(version_title(&version, Language::English), "Agent request");
        version.name = Some("サビ案".into());
        assert_eq!(version_title(&version, Language::English), "サビ案");
    }
}

#[cfg(test)]
mod window_tests {
    use super::*;
    use crate::dock::Panel;
    use crate::harness::{click, open, paint, remove_project_folder};
    use gpui::TestAppContext;

    /// `harness::click` takes a selector that lives as long as the test binary.
    fn selector(name: String) -> &'static str {
        Box::leak(name.into_boxed_str())
    }

    fn track_names(app: &gpui::Entity<AurisApp>, cx: &mut gpui::VisualTestContext) -> Vec<String> {
        app.read_with(cx, |this, _| {
            this.session
                .project()
                .tracks
                .iter()
                .map(|track| track.name.clone())
                .collect()
        })
    }

    #[gpui::test]
    fn a_named_version_shows_what_changed_since_and_comes_back_as_one_undoable_edit(
        cx: &mut TestAppContext,
    ) {
        let (app, cx) = open(cx);
        let root = tempfile::tempdir().unwrap().keep();
        app.update(cx, |this, _| {
            this.session.save_as(&root.join("Song.auris")).unwrap();
            this.show_panel(Panel::History);
        });
        paint(&app, cx);

        click("history-name-version", cx);
        cx.simulate_input("verse-take");
        cx.update(|window, cx| app.update(cx, |this, cx| this.commit_prompt(window, cx)));
        let named = app.read_with(cx, |this, _| {
            assert!(this.prompt.is_none(), "the name was taken");
            this.history
                .selected
                .expect("the version just named is the one shown")
        });

        app.update(cx, |this, _| {
            this.session.add_bus_track("Strings");
        });
        paint(&app, cx);
        app.read_with(cx, |this, _| {
            assert_eq!(
                this.history
                    .versions
                    .first()
                    .and_then(|v| v.name.as_deref()),
                Some("verse-take"),
                "newest first"
            );
            let comparison = this.history.comparison.as_ref().expect("a comparison");
            let diff = comparison.outcome.as_ref().expect("the version reads");
            assert_eq!(change_lines(diff, Language::English), ["Strings: added"]);
        });

        click(selector(format!("history-restore-{named}")), cx);
        assert!(!track_names(&app, cx).contains(&"Strings".to_owned()));
        app.update(cx, |this, _| {
            this.session.undo();
        });
        assert!(track_names(&app, cx).contains(&"Strings".to_owned()));

        remove_project_folder(&app, cx, &root);
    }

    #[gpui::test]
    fn listen_switches_between_a_version_and_the_song(cx: &mut TestAppContext) {
        let (app, cx) = open(cx);
        let root = tempfile::tempdir().unwrap().keep();
        let take = app.update(cx, |this, _| {
            this.session.save_as(&root.join("Song.auris")).unwrap();
            this.name_version("take").unwrap();
            this.session.add_bus_track("Later");
            this.show_panel(Panel::History);
            this.history.selected.unwrap()
        });
        paint(&app, cx);
        let listen = selector(format!("history-listen-{take}"));
        let hearing = |app: &gpui::Entity<AurisApp>, cx: &mut gpui::VisualTestContext| {
            app.read_with(cx, |this, _| this.session.audition().map(str::to_owned))
        };

        paint(&app, cx);
        click(listen, cx);
        assert_eq!(hearing(&app, cx).as_deref(), Some("take"));
        paint(&app, cx);
        assert!(
            cx.debug_bounds("history-hearing").is_some(),
            "the panel says so"
        );
        paint(&app, cx);
        click(listen, cx);
        assert_eq!(hearing(&app, cx), None, "pressed again, the song");

        paint(&app, cx);
        click(listen, cx);
        paint(&app, cx);
        click("history-hear-song", cx);
        assert_eq!(hearing(&app, cx), None);

        paint(&app, cx);
        click(listen, cx);
        app.update(cx, |this, _| {
            this.session.add_bus_track("Edit");
            this.session.poll();
        });
        assert_eq!(
            hearing(&app, cx),
            None,
            "an edit is heard, so it ends the audition"
        );

        paint(&app, cx);
        click(listen, cx);
        app.update(cx, |this, _| this.toggle_panel(Panel::History));
        paint(&app, cx);
        assert_eq!(
            hearing(&app, cx),
            None,
            "nothing on screen would say it is playing"
        );

        remove_project_folder(&app, cx, &root);
    }

    #[gpui::test]
    fn a_name_already_taken_keeps_the_prompt_open(cx: &mut TestAppContext) {
        let (app, cx) = open(cx);
        let root = tempfile::tempdir().unwrap().keep();
        app.update(cx, |this, _| {
            this.session.save_as(&root.join("Song.auris")).unwrap();
            this.session.name_version("chorus").unwrap();
            this.show_panel(Panel::History);
        });
        paint(&app, cx);
        click("history-name-version", cx);
        cx.simulate_input("chorus");
        cx.update(|window, cx| app.update(cx, |this, cx| this.commit_prompt(window, cx)));
        app.read_with(cx, |this, _| {
            assert!(this.prompt.is_some(), "the person can choose another name");
            let named = this
                .history
                .versions
                .iter()
                .filter(|version| version.name.as_deref() == Some("chorus"))
                .count();
            assert_eq!(named, 1);
        });
        remove_project_folder(&app, cx, &root);
    }

    #[gpui::test]
    fn the_edits_an_undo_walked_back_from_are_offered_back(cx: &mut TestAppContext) {
        let (app, cx) = open(cx);
        app.update(cx, |this, _| {
            this.session.add_bus_track("Kept");
            this.session.undo();
            this.session.add_bus_track("Instead");
            this.show_panel(Panel::History);
        });
        paint(&app, cx);
        let branch = app.read_with(cx, |this, _| {
            assert_eq!(this.history.error, None, "an unsaved song is not a fault");
            this.session.undo_branches()[0].id
        });
        click(selector(format!("history-branch-restore-{branch}")), cx);
        let names = track_names(&app, cx);
        assert!(names.contains(&"Kept".to_owned()), "{names:?}");
        assert!(!names.contains(&"Instead".to_owned()), "{names:?}");
    }
}
