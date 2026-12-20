//! Local issue drafts. Only the exact reviewed Markdown can reach the system clipboard.
use super::{PianoRoll, button, issue_ui, ui_language};
use crate::gpui::{Context, Div, div, prelude::*, px};
use auris_i18n::Key;
use auris_session::issue_report::{ContextKind, Draft};
use gpui_mobile::android::jni as mobile_jni;
use jni::{jni_sig, jni_str, objects::JValue};
use std::sync::Arc;

const CRASH: ContextKind = ContextKind::CrashReport;

pub(super) struct Report {
    identity: std::sync::Arc<()>,
    draft: Draft,
    proposal: Option<auris_session::issue_report::Suggestion>,
    excerpts: [Option<String>; ContextKind::ALL.len()],
    reviewing: Option<ContextKind>,
    paths: Vec<String>,
    pending: Option<std::sync::Arc<()>>,
    confirmation: Option<String>,
    diagnosis: Option<auris_agent::issue_diagnosis::DiagnosisJob>,
    preview: Option<String>,
    status: Option<String>,
}

fn copy(markdown: &str, open_github: bool) -> Result<bool, String> {
    crate::gpui_android::copy_private_text(markdown)?;
    if !open_github {
        return Ok(true);
    }
    mobile_jni::with_env(|env| {
        let activity = mobile_jni::activity(env)?;
        let destination = env
            .new_string(issue_ui::NEW_ISSUE)
            .map_err(|e| e.to_string())?;
        env.call_method(
            &activity,
            jni_str!("openWebPage"),
            jni_sig!("(Ljava/lang/String;)Z"),
            &[JValue::Object(&destination)],
        )
        .and_then(|v| v.z())
        .map_err(|e| e.to_string())
    })
}

impl PianoRoll {
    pub(crate) fn start_suggested_issue(
        &mut self,
        proposal: auris_session::issue_report::Suggestion,
        cx: &mut Context<Self>,
    ) {
        self.start_issue(cx);
        if let Some(report) = &mut self.issue {
            report.proposal = Some(proposal);
        }
    }
    pub(super) fn start_issue(&mut self, cx: &mut Context<Self>) {
        let paths = [
            self.android_app.internal_data_path(),
            self.editor
                .as_ref()
                .ok()
                .and_then(|e| e.document().parent().map(|p| p.to_owned())),
            Some(std::env::temp_dir()),
        ]
        .into_iter()
        .flatten()
        .flat_map(|p| [Some(p.clone()), p.canonicalize().ok()])
        .flatten()
        .map(|p| p.display().to_string())
        .collect::<Vec<_>>();
        let crash = self.crash.as_ref().or_else(|| {
            self.project_browser
                .about
                .as_ref()
                .and_then(|a| a.crash.as_ref())
        });
        let draft = Draft::new(
            String::new(),
            Key::IssueTemplate.get(ui_language()).into(),
            auris_session::diagnostics::build_line(concat!(
                "Auris Studio Android ",
                env!("CARGO_PKG_VERSION")
            )),
        );
        self.issue = Some(Report {
            identity: Default::default(),
            draft,
            proposal: None,
            excerpts: std::array::from_fn(|index| {
                if index == CRASH.index() {
                    crash.map(|c| issue_ui::crash_excerpt(&c.text, &paths))
                } else {
                    None
                }
            }),
            reviewing: self.reviewing_crash.then_some(CRASH),
            paths,
            pending: None,
            confirmation: None,
            diagnosis: None,
            preview: None,
            status: None,
        });
        cx.notify();
    }
    pub(super) fn leave_issue(&mut self, cx: &mut Context<Self>) {
        if let Some(report) = &mut self.issue {
            report.status = None;
            if report.diagnosis.take().is_some() {
                report.status = Some(Key::IssueAiStopped.get(ui_language()).into());
            } else if report.confirmation.take().is_none() && report.preview.take().is_none() {
                if report.reviewing.take().is_some() {
                    report.pending = None;
                } else {
                    self.issue = None;
                }
            }
        }
        cx.notify();
    }
    fn send_issue(&mut self, cx: &mut Context<Self>) {
        let Some(report) = &mut self.issue else {
            return;
        };
        let Some(body) = issue_ui::approved_body(&report.draft, &mut report.confirmation) else {
            cx.notify();
            return;
        };
        cx.notify();
        match self.agent.start_issue_diagnosis(body) {
            Ok(job) => report.diagnosis = Some(job),
            Err(error) => {
                report.status = Some(auris_session::issue_report::redact(&error, &report.paths));
                return;
            }
        }
        let identity = report.identity.clone();
        cx.spawn(async move |view, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(100))
                    .await;
                let pending = view.update(cx, |view, cx| {
                    let Some(report) = &mut view.issue else {
                        return false;
                    };
                    if !std::sync::Arc::ptr_eq(&identity, &report.identity) {
                        return false;
                    }
                    let Some(job) = &report.diagnosis else {
                        return false;
                    };
                    let Some(result) = job.poll() else {
                        return true;
                    };
                    report.diagnosis = None;
                    match result {
                        Ok(text) => report.draft.set_analysis(&text),
                        Err(error) => {
                            report.status =
                                Some(auris_session::issue_report::redact(&error, &report.paths))
                        }
                    }
                    report.preview = Some(report.draft.markdown());
                    cx.notify();
                    false
                });
                if !matches!(pending, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    fn review_issue_context(&mut self, kind: ContextKind, cx: &mut Context<Self>) {
        let Some(report) = &mut self.issue else {
            return;
        };
        report.reviewing = Some(kind);
        report.status = None;
        cx.notify();
        if report.excerpts[kind.index()].is_some() {
            return;
        }
        let token = std::sync::Arc::new(());
        report.pending = Some(token.clone());
        let paths = report.paths.clone();
        let prompts = if kind == ContextKind::CompositionPrompts {
            self.agent.report_prompts()
        } else {
            String::new()
        };
        let store = self.agent.workshop_store();
        let job = cx.background_executor().spawn(async move {
            issue_ui::load_context(kind, prompts, &paths, || store)
                .map_err(|e| auris_session::issue_report::redact(&e, &paths))
        });
        cx.spawn(async move |view, cx| {
            let result = job.await;
            let _ = view.update(cx, |view, cx| {
                let Some(report) = &mut view.issue else {
                    return;
                };
                if !report
                    .pending
                    .as_ref()
                    .is_some_and(|p| std::sync::Arc::ptr_eq(p, &token))
                {
                    return;
                }
                report.pending = None;
                match result {
                    Ok(text) => report.excerpts[kind.index()] = Some(text),
                    Err(error) => report.status = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save_reviewed_log(&mut self, cx: &mut Context<Self>) {
        let Some(report) = &mut self.issue else {
            return;
        };
        let Some(kind) = report.reviewing else { return };
        let name = match kind {
            ContextKind::UsageLogs => "auris-session.txt",
            ContextKind::CrashReport => "auris-crash.txt",
            _ => return,
        };
        let Some(text) = report.excerpts[kind.index()].as_ref() else {
            return;
        };
        if report.pending.is_some() || text.trim().is_empty() {
            return;
        }
        let text = text.clone();
        let token = Arc::new(());
        report.pending = Some(token.clone());
        report.status = None;
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            let result: crate::editor::Result<_> = async {
                let staging = executor
                    .spawn(async move {
                        let dir = tempfile::tempdir()?;
                        std::fs::write(dir.path().join(name), text)?;
                        Ok::<_, std::io::Error>(dir)
                    })
                    .await?;
                let reply = crate::gpui_document_picker::export_file(
                    &staging.path().join(name),
                    name,
                    "text/plain",
                )?;
                super::media::picked_file(&executor, reply).await
            }
            .await;
            let _ = view.update(cx, |view, cx| {
                let Some(report) = &mut view.issue else {
                    return;
                };
                if !report
                    .pending
                    .as_ref()
                    .is_some_and(|p| Arc::ptr_eq(p, &token))
                {
                    return;
                }
                report.pending = None;
                report.status = match result {
                    Ok(Some(label)) => Some(format!(
                        "{} · {}",
                        Key::MobileLogSaved.get(ui_language()),
                        label.display()
                    )),
                    Ok(None) => None,
                    Err(error) => Some(auris_session::issue_report::redact(
                        &error.to_string(),
                        &report.paths,
                    )),
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn edit_issue(&mut self, key: Key, cx: &mut Context<Self>) {
        let Some(report) = &self.issue else {
            return;
        };
        let identity = report.identity.clone();
        let reviewing = report.reviewing;
        let value = match key {
            Key::IssueTitle => report.draft.title.clone(),
            Key::IssueDescription => report.draft.description.clone(),
            _ => report
                .reviewing
                .and_then(|kind| report.excerpts[kind.index()].clone())
                .unwrap_or_default(),
        };
        self.request_text_with_mode(
            key.get(ui_language()),
            &value,
            !matches!(key, Key::IssueTitle),
            move |view, value, cx| {
                let Some(report) = &mut view.issue else {
                    return;
                };
                if !std::sync::Arc::ptr_eq(&identity, &report.identity)
                    || reviewing != report.reviewing
                {
                    return;
                }
                report.draft.clear_analysis();
                report.confirmation = None;
                report.diagnosis = None;
                report.preview = None;
                report.status = None;
                match key {
                    Key::IssueTitle => {
                        let body = report.draft.description.clone();
                        issue_ui::fields(&mut report.draft, value, &body);
                    }
                    Key::IssueDescription => {
                        let title = report.draft.title.clone();
                        issue_ui::fields(&mut report.draft, &title, value);
                    }
                    _ => {
                        if let Some(kind) = report.reviewing {
                            report.draft.revoke_context(kind);
                            report.excerpts[kind.index()] =
                                Some(auris_session::issue_report::bounded(value, 12000));
                        }
                    }
                }
                cx.notify();
            },
            cx,
        )
    }
}

fn lines(text: &str) -> Div {
    div().flex().flex_col().flex_shrink_0().children(
        text.split('\n')
            .map(|line| {
                div().flex_shrink_0().text_sm().child(if line.is_empty() {
                    " ".to_owned()
                } else {
                    line.to_owned()
                })
            })
            .collect::<Vec<_>>(),
    )
}

impl Report {
    pub(super) fn render(&self, available: bool, cx: &Context<PianoRoll>) -> Div {
        let t = |key: Key| key.get(ui_language());
        let preview = self.preview.is_some();
        let id = if self.confirmation.is_some() {
            "issue-confirm"
        } else if preview {
            "issue-markdown"
        } else if self.reviewing.is_some() {
            "issue-context"
        } else {
            "issue-form"
        };
        let mut body = div()
            .id(id)
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap(px(10.));
        let mut actions = div().flex().flex_wrap().gap(px(8.)).child(
            button(
                "issue-back",
                t(if self.diagnosis.is_some() || self.confirmation.is_some() {
                    Key::Cancel
                } else if preview || self.reviewing.is_some() {
                    Key::WorkshopBack
                } else {
                    Key::Close
                }),
            )
            .on_click(cx.listener(|v, _, _, cx| v.leave_issue(cx))),
        );
        if let Some(markdown) = &self.confirmation {
            body = body
                .child(lines(t(Key::IssueAiConsent)))
                .child(lines(markdown))
                .child(
                    button("issue-ai-send", t(Key::IssueAiSend))
                        .block()
                        .w_full()
                        .py_2()
                        .h_auto()
                        .min_h(px(44.))
                        .flex_shrink_0()
                        .on_click(cx.listener(|v, _, _, cx| v.send_issue(cx))),
                );
        } else if self.diagnosis.is_some() {
            body = body.child(lines(t(Key::IssueAiWorking)));
        } else if let Some(markdown) = &self.preview {
            body = body
                .child(lines(issue_ui::handoff_help(ui_language())))
                .child(lines(markdown));
            for (id, key, open) in [
                ("issue-copy", Key::IssueCopy, false),
                ("issue-github", Key::IssueGithub, true),
            ] {
                actions = actions.child(button(id, t(key)).h_auto().min_h(px(40.)).on_click(
                    cx.listener(move |v, _, _, cx| {
                        if let Some(report) = &mut v.issue
                            && let Some(text) = &report.preview
                        {
                            let copied = Key::IssueCopied.get(ui_language());
                            report.status = Some(match copy(text, open) {
                                Ok(true) => copied.into(),
                                Ok(false) => format!("{copied} · {}", issue_ui::NEW_ISSUE),
                                Err(error) => error,
                            });
                            cx.notify();
                        }
                    }),
                ));
            }
        } else if let Some(kind) = self.reviewing {
            let excerpt = self.excerpts[kind.index()].as_deref().unwrap_or_default();
            body = body.child(lines(t(Key::IssuePrivacy)));
            if self.pending.is_some() {
                body = body.child(lines(t(Key::IssueLoading)));
            } else if self.status.is_none() || !excerpt.is_empty() {
                if excerpt.is_empty() {
                    body = body.child(lines(t(Key::IssueNoContext)));
                }
                body = body
                    .child(
                        button("edit-excerpt", t(issue_ui::category_key(kind)))
                            .block()
                            .w_full()
                            .py_2()
                            .text_sm()
                            .h_auto()
                            .min_h(px(44.))
                            .flex_shrink_0()
                            .on_click(cx.listener(move |v, _, _, cx| {
                                v.edit_issue(issue_ui::category_key(kind), cx)
                            })),
                    )
                    .child(lines(excerpt));
            }
            if matches!(kind, ContextKind::UsageLogs | ContextKind::CrashReport)
                && self.pending.is_none()
                && !excerpt.trim().is_empty()
            {
                actions = actions.child(
                    button("issue-save-log", t(Key::MobileSaveLog))
                        .min_h(px(44.))
                        .on_click(cx.listener(|v, _, _, cx| v.save_reviewed_log(cx))),
                );
            }
            let included = self.draft.includes(kind);
            if self.pending.is_none() && (included || !excerpt.trim().is_empty()) {
                actions = actions.child(
                    button(
                        "issue-consent",
                        t(if included {
                            Key::IssueExcludeContext
                        } else {
                            Key::IssueAllowContext
                        }),
                    )
                    .on_click(cx.listener(move |v, _, _, cx| {
                        if let Some(report) = &mut v.issue
                            && let Some(text) = &report.excerpts[kind.index()]
                        {
                            if report.draft.includes(kind) {
                                report.draft.revoke_context(kind);
                            } else {
                                report.draft.approve_context(kind, text.clone());
                            }
                            report.reviewing = None;
                            cx.notify();
                        }
                    })),
                );
            }
        } else {
            if let Some(proposal) = &self.proposal {
                body = body
                    .child(issue_ui::proposal(proposal, ui_language()))
                    .child(
                        button("issue-proposal-allow", t(Key::IssueProposalAllow))
                            .h_auto()
                            .min_h(px(44.))
                            .flex_shrink_0()
                            .on_click(cx.listener(|v, _, _, cx| {
                                if let Some(report) = &mut v.issue
                                    && let Some(proposal) = report.proposal.take()
                                {
                                    report.draft.clear_analysis();
                                    issue_ui::fields(
                                        &mut report.draft,
                                        &proposal.title,
                                        &proposal.explanation,
                                    );
                                    cx.notify();
                                }
                            })),
                    )
                    .child(
                        button("issue-proposal-exclude", t(Key::IssueExcludeContext))
                            .flex_shrink_0()
                            .on_click(cx.listener(|v, _, _, cx| {
                                if let Some(report) = &mut v.issue {
                                    report.proposal = None;
                                    cx.notify();
                                }
                            })),
                    );
            }
            for (id, key, value) in [
                ("issue-title", Key::IssueTitle, &self.draft.title),
                (
                    "issue-description",
                    Key::IssueDescription,
                    &self.draft.description,
                ),
            ] {
                body = body
                    .child(
                        button(id, t(key))
                            .h_auto()
                            .min_h(px(44.))
                            .flex_shrink_0()
                            .on_click(cx.listener(move |v, _, _, cx| v.edit_issue(key, cx))),
                    )
                    .child(lines(value));
            }
            body = body.child(lines(t(Key::IssuePrivacy)));
            for kind in ContextKind::ALL {
                if kind == CRASH && self.excerpts[kind.index()].is_none() {
                    continue;
                }
                body = body
                    .child(
                        button(
                            ("issue-excerpt", kind.index()),
                            t(issue_ui::category_key(kind)),
                        )
                        .block()
                        .w_full()
                        .py_2()
                        .text_sm()
                        .h_auto()
                        .min_h(px(44.))
                        .flex_shrink_0()
                        .on_click(cx.listener(move |v, _, _, cx| v.review_issue_context(kind, cx))),
                    )
                    .child(lines(t(if self.draft.includes(kind) {
                        Key::IssueIncluded
                    } else {
                        Key::IssueExcluded
                    })));
            }
            if self.draft.has_analysis() {
                body = body.child(
                    button("issue-remove-ai", t(Key::IssueAiRemove))
                        .block()
                        .w_full()
                        .py_2()
                        .h_auto()
                        .min_h(px(44.))
                        .flex_shrink_0()
                        .on_click(cx.listener(|v, _, _, cx| {
                            if let Some(report) = &mut v.issue {
                                report.draft.clear_analysis();
                                report.status = None;
                                cx.notify();
                            }
                        })),
                );
            }
            if !available {
                body = body.child(lines(t(Key::IssueAiUnavailable)));
            }
            if issue_ui::ready(&self.draft) {
                if available {
                    body = body.child(
                        button("issue-investigate", t(Key::IssueInvestigate))
                            .block()
                            .w_full()
                            .py_2()
                            .h_auto()
                            .min_h(px(44.))
                            .flex_shrink_0()
                            .on_click(cx.listener(|v, _, _, cx| {
                                if let Some(report) = &mut v.issue {
                                    report.status = None;
                                    report.confirmation = Some(report.draft.markdown());
                                    cx.notify();
                                }
                            })),
                    );
                }
                actions = actions.child(button("issue-preview", t(Key::IssuePreview)).on_click(
                    cx.listener(|v, _, _, cx| {
                        if let Some(report) = &mut v.issue {
                            report.preview = Some(report.draft.markdown());
                            cx.notify();
                        }
                    }),
                ));
            }
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(t(Key::IssueDraft))
            .child(body)
            .children(self.status.clone())
            .child(actions)
    }
}
