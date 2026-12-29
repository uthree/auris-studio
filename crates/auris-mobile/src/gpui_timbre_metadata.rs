//! Category corrections and the optional, metadata-only naming request.

use crate::gpui_roll::palette;
use crate::gpui_roll::ui_language;
use std::{collections::BTreeMap, io::ErrorKind, path::PathBuf, time::Duration};

use auris_agent::timbre_names::{ClusterName, TimbreNamer};
use auris_session::{Session, SoundIcon, TimbreCluster, TimbreMap, TimbreSound, TimbreSource};

use super::{Key, PianoRoll, button, labels, t};
use crate::gpui::{Context, Div, Svg, div, prelude::*, px, rgb, svg};

pub(in crate::gpui_roll) struct TimbreCategories {
    path: Option<PathBuf>,
    icons: BTreeMap<String, SoundIcon>,
}

impl TimbreCategories {
    pub(in crate::gpui_roll) fn load(path: Option<PathBuf>) -> Self {
        let icons = path
            .as_ref()
            .and_then(|path| match std::fs::read(path) {
                Ok(bytes) => serde_json::from_slice(&bytes)
                    .map_err(|error| {
                        log::warn!("could not load sound categories: {error}");
                    })
                    .ok(),
                Err(error) if error.kind() == ErrorKind::NotFound => None,
                Err(error) => {
                    log::warn!("could not read sound categories: {error}");
                    None
                }
            })
            .unwrap_or_default();
        Self { path, icons }
    }

    fn icon(&self, session: &Session, sound: &TimbreSound) -> Option<SoundIcon> {
        self.icons.get(&session.library_sound_key(sound)?).copied()
    }

    fn set(&mut self, key: String, icon: Option<SoundIcon>) -> Result<(), String> {
        if self.icons.get(&key).copied() == icon {
            return Ok(());
        }
        let path = self
            .path
            .as_ref()
            .ok_or_else(|| t(Key::MobileCategoryStorage))?;
        let mut icons = self.icons.clone();
        if let Some(icon) = icon {
            icons.insert(key, icon);
        } else {
            icons.remove(&key);
        }
        let parent = path.parent().ok_or_else(|| t(Key::MobileCategoryStorage))?;
        let mut file =
            tempfile::NamedTempFile::new_in(parent).map_err(|error| error.to_string())?;
        serde_json::to_writer(file.as_file_mut(), &icons).map_err(|error| error.to_string())?;
        file.as_file()
            .sync_all()
            .map_err(|error| error.to_string())?;
        file.persist(path).map_err(|error| error.to_string())?;
        self.icons = icons;
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct TimbreMetadata {
    names: Vec<ClusterName>,
    namer: Option<TimbreNamer>,
    generation: u64,
    error: Option<String>,
    pub(super) editing_category: bool,
}

impl TimbreMetadata {
    pub(super) fn cancel_naming(&mut self) {
        self.namer = None;
        self.generation = self.generation.wrapping_add(1);
    }

    pub(super) fn reset_names(&mut self) {
        self.cancel_naming();
        self.names.clear();
        self.error = None;
    }

    fn suggestion(&self, cluster: usize) -> Option<&ClusterName> {
        self.names.iter().find(|name| name.id == cluster)
    }
}

pub(super) fn icon(family: SoundIcon, color: u32) -> Svg {
    svg()
        .data(labels::sound_icon_data(family))
        .size(px(16.))
        .flex_shrink_0()
        .text_color(rgb(color))
}

impl PianoRoll {
    pub(in crate::gpui_roll) fn timbre_library_icon(
        &self,
        session: &Session,
        instrument: &str,
        preset: Option<auris_session::prelude::PresetRef>,
        name: &str,
    ) -> Svg {
        let category = session
            .library_instrument_key(instrument, preset)
            .and_then(|key| self.timbre_categories.icons.get(&key).copied())
            .unwrap_or_else(|| {
                let inferred = SoundIcon::infer(name);
                if inferred != SoundIcon::Sound {
                    return inferred;
                }
                let map = self.current_timbre_map(session);
                map.and_then(|map| map.cluster_for(instrument, preset))
                    .map_or(inferred, |cluster| {
                        labels::cluster_icon(map, &self.timbre_finder.metadata.names, cluster)
                    })
            });
        icon(category, palette().text)
    }

    pub(super) fn timbre_group_label(&self, map: &TimbreMap, group: &TimbreCluster) -> Div {
        let suggested = self.timbre_finder.metadata.suggestion(group.id);
        let color = super::default_cluster_color(group.id).0;
        let family = labels::cluster_icon(Some(map), &self.timbre_finder.metadata.names, group.id);
        div()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(icon(family, color))
            .child(labels::group_name(
                group,
                &self.timbre_finder.metadata.names,
                super::ui_language(),
            ))
            .children(suggested.filter(|_| group.sound_count != 1).map(|_| {
                div()
                    .text_xs()
                    .text_color(rgb(palette().accent_text))
                    .child("AI")
            }))
    }

    pub(super) fn render_timbre_groups(
        &self,
        map: &TimbreMap,
        index: usize,
        cx: &Context<Self>,
    ) -> Div {
        let state = &self.timbre_finder;
        let title = if state.editing_group {
            Key::TimbreCloseGroups
        } else {
            Key::TimbreAssignGroup
        };
        let mut rows = div().flex().flex_col().gap(px(5.)).child(
            button("timbre-edit-group", t(title)).on_click(cx.listener(|view, _, _, cx| {
                view.timbre_finder.editing_group = !view.timbre_finder.editing_group;
                cx.notify();
            })),
        );
        if state.editing_group {
            for (row, (target, label)) in
                labels::group_choices(map, &state.metadata.names, super::ui_language())
                    .into_iter()
                    .enumerate()
            {
                let current = target == Some(map.clusters()[index]);
                let item = button(("timbre-group", row), label)
                    .min_h(px(44.))
                    .max_w_full()
                    .overflow_hidden();
                rows = rows.child(if current {
                    item.bg(rgb(palette().selected)).opacity(0.6)
                } else {
                    item.on_click(cx.listener(move |view, _, _, cx| {
                        if view.timbre_finder.selected == Some(index)
                            && view.timbre_finder.editing_group
                            && view.assign_timbre_group(index, target)
                        {
                            view.timbre_finder.metadata.reset_names();
                            view.timbre_finder.editing_group = false;
                            cx.notify();
                        }
                    }))
                });
            }
        }
        rows
    }

    pub(super) fn timbre_category(&self, map: &TimbreMap, index: usize) -> SoundIcon {
        let sound = &map.sounds[index];
        if let Some(icon) = self
            .editor
            .as_ref()
            .ok()
            .and_then(|editor| self.timbre_categories.icon(editor.session(), sound))
        {
            return icon;
        }
        let inferred = SoundIcon::infer(&sound.name);
        if inferred == SoundIcon::Sound
            && matches!(
                &sound.source,
                TimbreSource::Builtin(_) | TimbreSource::Font(_)
            )
        {
            labels::cluster_icon(
                Some(map),
                &self.timbre_finder.metadata.names,
                map.clusters()[index],
            )
        } else {
            inferred
        }
    }

    pub(super) fn render_timbre_categories(
        &self,
        map: &TimbreMap,
        index: usize,
        cx: &Context<Self>,
    ) -> Div {
        let category = self.timbre_category(map, index);
        let manual = self
            .editor
            .as_ref()
            .ok()
            .and_then(|editor| {
                self.timbre_categories
                    .icon(editor.session(), &map.sounds[index])
            })
            .is_some();
        let editing = self.timbre_finder.metadata.editing_category;
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                button(
                    "timbre-edit-category",
                    format!(
                        "{} · {}",
                        t(labels::sound_icon_label(category)),
                        t(Key::TimbreMapEditIcon)
                    ),
                )
                .child(icon(category, palette().text))
                .justify_between()
                .on_click(cx.listener(|view, _, _, cx| {
                    view.timbre_finder.metadata.editing_category =
                        !view.timbre_finder.metadata.editing_category;
                    cx.notify();
                })),
            )
            .when(editing, |rows| {
                rows.child(div().text_sm().child(t(Key::TimbreMapIconHint)))
                    .child(div().flex().flex_wrap().gap(px(6.)).children(
                        SoundIcon::ALL.iter().copied().map(|family| {
                            button(
                                ("timbre-category", family as usize),
                                t(labels::sound_icon_label(family)),
                            )
                            .gap(px(5.))
                            .child(icon(family, palette().text))
                            .when(family == category, |row| row.bg(rgb(palette().selected)))
                            .on_click(cx.listener(
                                move |view, _, _, cx| view.set_timbre_category(Some(family), cx),
                            ))
                        }),
                    ))
                    .when(manual, |rows| {
                        rows.child(
                            button("timbre-auto-category", t(Key::TimbreMapAutoIcon)).on_click(
                                cx.listener(|view, _, _, cx| view.set_timbre_category(None, cx)),
                            ),
                        )
                    })
            })
    }

    fn set_timbre_category(&mut self, category: Option<SoundIcon>, cx: &mut Context<Self>) {
        let Some(key) = self.editor.as_ref().ok().and_then(|editor| {
            let session = editor.session();
            let map = self.current_timbre_map(session)?;
            session.library_sound_key(map.sounds.get(self.timbre_finder.selected?)?)
        }) else {
            return;
        };
        self.message = self
            .timbre_categories
            .set(key, category)
            .err()
            .map(Into::into);
        cx.notify();
    }

    pub(super) fn render_timbre_naming(&self, cx: &Context<Self>) -> Div {
        let metadata = &self.timbre_finder.metadata;
        let running = metadata.namer.is_some();
        let available = self.agent.can_name_timbre_clusters();
        div()
            .flex()
            .flex_col()
            .gap(px(5.))
            .child(div().text_sm().child(t(if metadata.names.is_empty() {
                Key::TimbreMapRepresentativeNames
            } else {
                Key::TimbreMapAiNames
            })))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .child(
                        button(
                            "timbre-name-clusters",
                            t(if running {
                                Key::TimbreMapNaming
                            } else {
                                Key::TimbreMapNameWithAi
                            }),
                        )
                        .when(running || !available, |row| row.opacity(0.48))
                        .on_click(cx.listener(|view, _, _, cx| view.name_timbre_clusters(cx))),
                    )
                    .when(running, |rows| {
                        rows.child(button("timbre-cancel-naming", t(Key::Cancel)).on_click(
                            cx.listener(|view, _, _, cx| {
                                view.timbre_finder.metadata.cancel_naming();
                                cx.notify();
                            }),
                        ))
                    })
                    .when(!running && !metadata.names.is_empty(), |rows| {
                        rows.child(
                            button("timbre-reset-names", t(Key::TimbreMapResetNames)).on_click(
                                cx.listener(|view, _, _, cx| {
                                    view.timbre_finder.metadata.reset_names();
                                    cx.notify();
                                }),
                            ),
                        )
                    }),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(palette().muted))
                    .child(t(if available {
                        Key::TimbreMapNamingHint
                    } else {
                        Key::TimbreMapConfigureAi
                    })),
            )
            .children(metadata.error.as_ref().map(|error| {
                div()
                    .text_sm()
                    .child(format!("{} · {error}", t(Key::TimbreMapNamingFailed)))
            }))
    }

    fn name_timbre_clusters(&mut self, cx: &mut Context<Self>) {
        if !self.agent.can_name_timbre_clusters() || self.timbre_finder.metadata.namer.is_some() {
            return;
        }
        let Ok(editor) = &self.editor else { return };
        let session = editor.session();
        let Some(map) = self.current_timbre_map(session) else {
            return;
        };
        let summaries = map.cluster_summaries_with_icons(|sound| {
            self.timbre_categories
                .icon(session, sound)
                .unwrap_or_else(|| SoundIcon::infer(&sound.name))
        });
        let metadata = &mut self.timbre_finder.metadata;
        metadata.error = None;
        match self
            .agent
            .start_timbre_naming(&summaries, ui_language().code())
        {
            Ok(namer) => metadata.namer = Some(namer),
            Err(error) => {
                metadata.error = Some(error);
                cx.notify();
                return;
            }
        }
        let generation = metadata.generation;
        cx.notify();
        cx.spawn(async move |view, cx| {
            let executor = cx.background_executor().clone();
            loop {
                executor.timer(Duration::from_millis(100)).await;
                let running = view
                    .update(cx, |host, cx| {
                        let state = &mut host.timbre_finder.metadata;
                        if state.generation != generation {
                            return false;
                        }
                        let Some(namer) = &mut state.namer else {
                            return false;
                        };
                        let Some(result) = namer.poll() else {
                            return true;
                        };
                        state.namer = None;
                        match result {
                            Ok(names) => state.names = names,
                            Err(error) => state.error = Some(error),
                        }
                        cx.notify();
                        false
                    })
                    .unwrap_or(false);
                if !running {
                    break;
                }
            }
        })
        .detach();
    }
}
