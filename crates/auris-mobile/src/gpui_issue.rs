//! Local issue drafts. Only the exact reviewed Markdown can reach the system clipboard.
use super::{PianoRoll, button, issue_ui, ui_language};
use crate::gpui::{Context, Div, div, prelude::*, px};
use auris_i18n::Key;
use auris_session::issue_report::{ContextKind, Draft};
use gpui_mobile::android::jni as mobile_jni;
use jni::{jni_sig, jni_str, objects::JValue};

const CRASH: ContextKind = ContextKind::CrashReport;

pub(super) struct Report {
    draft: Draft,
    proposal: Option<auris_session::issue_report::Suggestion>,
    excerpt: Option<String>,
    reviewing: bool,
    preview: Option<String>,
    status: Option<String>,
}

fn copy(markdown: &str, open_github: bool) -> Result<bool, String> {
    mobile_jni::with_env(|env| {
        let activity = mobile_jni::activity(env)?;
        let text = env.new_string(markdown).map_err(|e| e.to_string())?;
        let copied = env
            .call_method(
                &activity,
                jni_str!("copyIssueDraft"),
                jni_sig!("(Ljava/lang/String;)Z"),
                &[JValue::Object(&text)],
            )
            .and_then(|v| v.z())
            .map_err(|e| e.to_string())?;
        if !copied {
            return Err("Could not copy the draft".into());
        }
        if !open_github {
            return Ok(true);
        }
        let destination = env
            .new_string(issue_ui::NEW_ISSUE)
            .map_err(|e| e.to_string())?;
        env.call_method(
            &activity,
            jni_str!("openIssuePage"),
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
            draft,
            proposal: None,
            excerpt: crash.map(|c| issue_ui::crash_excerpt(&c.text, &paths)),
            reviewing: self.reviewing_crash,
            preview: None,
            status: None,
        });
        cx.notify();
    }
    pub(super) fn leave_issue(&mut self, cx: &mut Context<Self>) {
        if let Some(report) = &mut self.issue {
            report.status = None;
            if report.preview.take().is_none() {
                if report.reviewing {
                    report.reviewing = false;
                } else {
                    self.issue = None;
                }
            }
        }
        cx.notify();
    }
    fn edit_issue(&mut self, key: Key, cx: &mut Context<Self>) {
        let Some(report) = &self.issue else {
            return;
        };
        let value = match key {
            Key::IssueTitle => report.draft.title.clone(),
            Key::IssueDescription => report.draft.description.clone(),
            _ => report.excerpt.clone().unwrap_or_default(),
        };
        self.request_text_with_mode(
            key.get(ui_language()),
            &value,
            !matches!(key, Key::IssueTitle),
            move |view, value, cx| {
                let Some(report) = &mut view.issue else {
                    return;
                };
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
                        report.draft.revoke_context(CRASH);
                        report.excerpt = Some(auris_session::issue_report::bounded(value, 12000));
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
    pub(super) fn render(&self, cx: &Context<PianoRoll>) -> Div {
        let t = |key: Key| key.get(ui_language());
        let preview = self.preview.is_some();
        let id = if preview {
            "issue-markdown"
        } else if self.reviewing {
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
                t(if preview || self.reviewing {
                    Key::WorkshopBack
                } else {
                    Key::Close
                }),
            )
            .on_click(cx.listener(|v, _, _, cx| v.leave_issue(cx))),
        );
        if let Some(markdown) = &self.preview {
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
        } else if self.reviewing {
            let excerpt = self.excerpt.as_deref().unwrap_or_default();
            body =
                body.child(lines(t(Key::IssuePrivacy)))
                    .child(button("edit-excerpt", t(Key::IssueCrashReport)).on_click(
                        cx.listener(|v, _, _, cx| v.edit_issue(Key::IssueCrashReport, cx)),
                    ))
                    .child(lines(excerpt));
            let included = self.draft.includes(CRASH);
            if included || !excerpt.trim().is_empty() {
                actions = actions.child(
                    button(
                        "issue-consent",
                        t(if included {
                            Key::IssueExcludeContext
                        } else {
                            Key::IssueAllowContext
                        }),
                    )
                    .on_click(cx.listener(|v, _, _, cx| {
                        if let Some(report) = &mut v.issue
                            && let Some(text) = &report.excerpt
                        {
                            if report.draft.includes(CRASH) {
                                report.draft.revoke_context(CRASH);
                            } else {
                                report.draft.approve_context(CRASH, text.clone());
                            }
                            report.reviewing = false;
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
            if self.excerpt.is_some() {
                body =
                    body.child(lines(t(Key::IssuePrivacy)))
                        .child(button("issue-excerpt", t(Key::IssueCrashReport)).on_click(
                            cx.listener(|v, _, _, cx| {
                                if let Some(report) = &mut v.issue {
                                    report.reviewing = true;
                                    cx.notify();
                                }
                            }),
                        ))
                        .child(lines(t(if self.draft.includes(CRASH) {
                            Key::IssueIncluded
                        } else {
                            Key::IssueExcluded
                        })));
            }
            if issue_ui::ready(&self.draft) {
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
