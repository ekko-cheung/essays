use super::theme::{
    CARD_RADIUS, EMPTY_STATE_GAP, EMPTY_STATE_ICON_OPACITY, EMPTY_STATE_ICON_SIZE,
    EMPTY_STATE_LABEL_SIZE, EMPTY_STATE_PADDING, METADATA_LINE_HEIGHT, METADATA_SIZE,
    NOTE_CARD_GAP, NOTE_CARD_MARGIN, NOTE_CARD_PADDING_X, NOTE_CARD_PADDING_Y,
    NOTE_SELECTION_WIDTH, NOTE_SUMMARY_LINE_HEIGHT, NOTE_SUMMARY_SIZE, NOTE_TITLE_LINE_HEIGHT,
    NOTE_TITLE_SIZE, SEARCH_HEIGHT, SIDEBAR_ACTION_WIDTH, SIDEBAR_COUNT_SIZE, SIDEBAR_ICON_GAP,
    SIDEBAR_INSET, SIDEBAR_ROW_GAP, SIDEBAR_ROW_HEIGHT, SIDEBAR_ROW_TEXT_SIZE, SIDEBAR_SECTION_GAP,
    SIDEBAR_TREE_INDENT, SMALL_RADIUS, TAG_FILL_OPACITY, TAG_HEIGHT, TAG_MAX_WIDTH, TAG_PADDING,
};
use super::*;
use chrono::{DateTime, Local, Utc};
use gpui_kit::assets::IconName as WorkspaceIcon;
use gpui_kit::base::input::Paste;
use gpui_kit::component::{
    Disableable, Icon, IconName, Selectable, Sizable,
    button::ButtonCustomVariant,
    checkbox::Checkbox,
    input::{Editor, Input, Textarea},
    menu::{DropdownMenu, PopupMenu, PopupMenuItem},
    scroll::ScrollableElement,
    tab::{Tab, TabBar},
    text::TextView,
    tooltip::Tooltip,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DropPosition {
    Before,
    Inside,
    After,
}

#[derive(Clone)]
struct NotebookDrag {
    id: String,
    name: String,
}

impl Render for NotebookDrag {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_3()
            .py_1()
            .border_1()
            .rounded(SMALL_RADIUS)
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(self.name.clone())
    }
}

impl Workspace {
    pub(super) fn sidebar(
        &self,
        sync_enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let all_notes = self.query.notebook_id.is_none();
        let tree_scroll = window
            .use_keyed_state("notebook-tree-scroll", cx, |_, _| ScrollHandle::new())
            .read(cx)
            .clone();
        let toolbar = div()
            .h_flex()
            .px(SIDEBAR_INSET * 2.)
            .pt(SIDEBAR_SECTION_GAP)
            .pb(SIDEBAR_ICON_GAP)
            .child(section_heading("NOTEBOOKS", cx))
            .child(
                Button::new("new-notebook")
                    .ghost()
                    .xsmall()
                    .rounded(SMALL_RADIUS)
                    .icon(IconName::Plus)
                    .accessibility_label("New notebook")
                    .tooltip("New notebook…")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.notebook_dialog(None, None, window, cx)
                    })),
            );
        let navigation = div()
            .id("notebook-tree")
            .v_flex()
            .flex_1()
            .min_h_0()
            .gap(SIDEBAR_ROW_GAP)
            .px(SIDEBAR_INSET)
            .overflow_y_scroll()
            .track_scroll(&tree_scroll)
            .child(
                Button::new("all-notes")
                    .ghost()
                    .small()
                    .h(SIDEBAR_ROW_HEIGHT)
                    .rounded(SMALL_RADIUS)
                    .w_full()
                    .accessibility_label("All notes")
                    .selected(all_notes)
                    .when(all_notes, |button| {
                        button
                            .bg(cx.theme().sidebar_accent)
                            .text_color(cx.theme().sidebar_accent_foreground)
                    })
                    .child(
                        div()
                            .h_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(SIDEBAR_ICON_GAP)
                            .pl(SIDEBAR_ACTION_WIDTH + SIDEBAR_ICON_GAP)
                            .child(
                                workspace_icon(WorkspaceIcon::Layers).text_color(if all_notes {
                                    cx.theme().ring
                                } else {
                                    cx.theme().muted_foreground
                                }),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(SIDEBAR_ROW_TEXT_SIZE)
                                    .child("All notes"),
                            ),
                    )
                    .on_click(
                        cx.listener(|this, _, window, cx| this.select_notebook(None, window, cx)),
                    ),
            )
            .children(self.notebook_rows(window.last_input_was_touch(), cx))
            .child(self.filters(cx));
        div()
            .v_flex()
            .size_full()
            .min_h_0()
            .bg(cx.theme().sidebar)
            .text_color(cx.theme().sidebar_foreground)
            .child(toolbar)
            .child(
                div()
                    .v_flex()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(navigation)
                    .vertical_scrollbar(&tree_scroll),
            )
            .child(self.sidebar_sync(sync_enabled, cx))
            .child(
                div()
                    .h_flex()
                    .justify_between()
                    .gap(SIDEBAR_ICON_GAP)
                    .p(SIDEBAR_INSET)
                    .border_t_1()
                    .border_color(cx.theme().sidebar_border)
                    .child(
                        Button::new("settings")
                            .ghost()
                            .small()
                            .rounded(SMALL_RADIUS)
                            .flex_1()
                            .text_color(cx.theme().secondary_foreground)
                            .accessibility_label("Settings")
                            .child(
                                div()
                                    .h_flex()
                                    .flex_1()
                                    .gap_2()
                                    .child(Icon::new(IconName::Settings).small())
                                    .child("Settings…"),
                            )
                            .on_click(
                                cx.listener(|this, _, window, cx| this.settings_dialog(window, cx)),
                            ),
                    )
                    .child(
                        Button::new("help")
                            .ghost()
                            .small()
                            .rounded(SMALL_RADIUS)
                            .icon(workspace_icon(WorkspaceIcon::CircleQuestionMark))
                            .accessibility_label("Keyboard shortcuts")
                            .tooltip("Keyboard shortcuts…")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.help_dialog(window, cx)),
                            ),
                    ),
            )
    }

    fn sidebar_sync(&self, sync_enabled: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let last_sync = self
            .service
            .last_sync_at()
            .ok()
            .flatten()
            .and_then(DateTime::<Utc>::from_timestamp_millis);
        let theme = cx.theme();
        let style = ButtonCustomVariant::new(cx)
            .foreground(theme.secondary_foreground)
            .hover(theme.list_hover)
            .active(theme.accent);
        div()
            .v_flex()
            .gap(SIDEBAR_ICON_GAP)
            .p(SIDEBAR_INSET)
            .child(
                div()
                    .h(SIDEBAR_ROW_HEIGHT)
                    .border_1()
                    .border_color(theme.sidebar_border)
                    .rounded(SMALL_RADIUS)
                    .child(
                        Button::new("sync-now")
                            .custom(style)
                            .small()
                            .h_full()
                            .rounded(SMALL_RADIUS)
                            .w_full()
                            .label(if self.syncing { "Syncing" } else { "Sync now" })
                            .loading(self.syncing)
                            .disabled(!sync_enabled)
                            .when(!sync_enabled, |button| {
                                button.tooltip("Enable sync in Settings")
                            })
                            .on_click(cx.listener(|this, _, _, cx| this.sync_now(cx))),
                    ),
            )
            .when_some(last_sync, |footer, date| {
                footer.child(
                    div()
                        .px(SIDEBAR_ICON_GAP)
                        .text_center()
                        .text_size(METADATA_SIZE)
                        .line_height(METADATA_LINE_HEIGHT)
                        .text_color(theme.muted_foreground)
                        .child(format!(
                            "Last synced {}",
                            date.with_timezone(&Local).format("%x %H:%M")
                        )),
                )
            })
    }

    fn filters(&self, cx: &mut Context<Self>) -> impl IntoElement {
        use super::dialogs::Metadata;

        let active = !self.query.status_ids.is_empty()
            || !self.query.tag_ids.is_empty()
            || self.query.no_status;
        let status_rows = self.statuses.iter().map(|status| {
            let id = status.id.clone();
            filter_row(
                format!("filter-status-{id}"),
                &status.name,
                status_marker(Some(status), cx),
                Some(status.note_count),
                self.query.status_ids.contains(&id),
                cx,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                toggle_id(&mut this.query.status_ids, &id);
                this.refresh_notes(cx);
            }))
        });
        let tag_rows = self.tags.iter().map(|tag| {
            let id = tag.id.clone();
            filter_row(
                format!("filter-tag-{id}"),
                &tag.name,
                workspace_icon(WorkspaceIcon::Tag).text_color(theme::tag_color(&tag.color, cx)),
                Some(tag.note_count),
                self.query.tag_ids.contains(&id),
                cx,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                toggle_id(&mut this.query.tag_ids, &id);
                this.refresh_notes(cx);
            }))
        });
        div()
            .v_flex()
            .child(
                filter_section()
                    .child(
                        div()
                            .h_flex()
                            .px(SIDEBAR_INSET)
                            .child(section_heading("STATUS", cx))
                            .when(active, |header| {
                                header.child(
                                    Button::new("clear-filters")
                                        .link()
                                        .xsmall()
                                        .label("Clear")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.query.status_ids.clear();
                                            this.query.tag_ids.clear();
                                            this.query.no_status = false;
                                            this.refresh_notes(cx);
                                        })),
                                )
                            })
                            .child(
                                Button::new("manage-statuses")
                                    .ghost()
                                    .xsmall()
                                    .rounded(SMALL_RADIUS)
                                    .icon(workspace_icon(WorkspaceIcon::SlidersVertical))
                                    .accessibility_label("Manage statuses")
                                    .tooltip("Manage statuses")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.manage_dialog(Metadata::Status, window, cx);
                                    })),
                            ),
                    )
                    .children(status_rows)
                    .child(
                        filter_row(
                            "filter-no-status".into(),
                            "No status",
                            status_marker(None, cx),
                            None,
                            self.query.no_status,
                            cx,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.query.no_status = !this.query.no_status;
                            this.refresh_notes(cx);
                        })),
                    ),
            )
            .child(
                filter_section()
                    .child(
                        div()
                            .h_flex()
                            .px(SIDEBAR_INSET)
                            .child(section_heading("TAGS", cx))
                            .child(
                                Button::new("manage-tags")
                                    .ghost()
                                    .xsmall()
                                    .rounded(SMALL_RADIUS)
                                    .icon(workspace_icon(WorkspaceIcon::SlidersVertical))
                                    .accessibility_label("Manage tags")
                                    .tooltip("Manage tags")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.manage_dialog(Metadata::Tag, window, cx);
                                    })),
                            ),
                    )
                    .children(tag_rows)
                    .when(self.tags.is_empty(), |section| {
                        section.child(
                            div()
                                .px(SIDEBAR_INSET)
                                .text_size(METADATA_SIZE)
                                .text_color(cx.theme().muted_foreground)
                                .child("No tags yet."),
                        )
                    }),
            )
    }

    fn notebook_rows(&self, touch: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        use std::collections::HashMap;
        let ids: HashSet<_> = self.notebooks.iter().map(|n| n.id.as_str()).collect();
        let mut children: HashMap<Option<&str>, Vec<&Notebook>> = HashMap::new();
        for item in &self.notebooks {
            let parent = item.parent_id.as_deref().filter(|id| ids.contains(id));
            children.entry(parent).or_default().push(item);
        }
        let mut stack: Vec<_> = children
            .get(&None)
            .into_iter()
            .flatten()
            .rev()
            .map(|node| (*node, 0usize))
            .collect();
        let mut rows = Vec::new();
        while let Some((node, depth)) = stack.pop() {
            let nested = children.get(&Some(node.id.as_str()));
            rows.push(self.notebook_row(node, depth, nested.is_some(), touch, cx));
            if !self.collapsed.contains(&node.id) {
                stack.extend(
                    nested
                        .into_iter()
                        .flatten()
                        .rev()
                        .map(|node| (*node, depth + 1)),
                );
            }
        }
        rows
    }

    fn notebook_row(
        &self,
        notebook: &Notebook,
        depth: usize,
        has_children: bool,
        touch: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        const ROW_HOVER_GROUP: &str = "notebook-row";

        let id = notebook.id.clone();
        let row_id: SharedString = id.clone().into();
        let selected = self.query.notebook_id.as_ref() == Some(&id);
        let collapsed = self.collapsed.contains(&id);
        let open_id = id.clone();
        let toggle = id.clone();
        let drag_id = id.clone();
        let drop_id = id.clone();
        let target = self
            .drop_target
            .as_ref()
            .filter(|(row, _)| row == &id)
            .map(|(_, position)| *position);
        let accent = cx.theme().ring;
        let notebook = notebook.clone();
        let entity = cx.entity().downgrade();
        let indent = SIDEBAR_TREE_INDENT * depth.min(12) as f32;
        let hover = if selected {
            cx.theme().sidebar_accent
        } else {
            cx.theme().list_hover
        };
        let notebook_button = ButtonCustomVariant::new(cx).foreground(if selected {
            cx.theme().sidebar_accent_foreground
        } else {
            cx.theme().secondary_foreground
        });
        div()
            .id(format!("notebook-row-{row_id}"))
            .group(ROW_HOVER_GROUP)
            .h_flex()
            .gap(SIDEBAR_ICON_GAP)
            .h(SIDEBAR_ROW_HEIGHT)
            .pl(indent)
            .pr(SIDEBAR_ICON_GAP)
            .rounded(SMALL_RADIUS)
            .when(selected, |row| row.bg(cx.theme().sidebar_accent))
            .hover(move |style| style.bg(hover))
            .border_t_1()
            .border_b_1()
            .border_color(gpui_kit::transparent_black())
            .drag_over::<NotebookDrag>(move |style, _, _, _| match target {
                Some(DropPosition::Before) => style.border_b_0().border_color(accent),
                Some(DropPosition::After) => style.border_t_0().border_color(accent),
                _ => style.bg(accent.opacity(0.17)),
            })
            .on_drag(
                NotebookDrag {
                    id: id.clone(),
                    name: notebook.name.clone(),
                },
                |drag, _, _, cx| cx.new(|_| drag.clone()),
            )
            .on_drag_move(
                cx.listener(move |this, event: &DragMoveEvent<NotebookDrag>, _, cx| {
                    let fraction =
                        (event.event.position.y - event.bounds.origin.y) / event.bounds.size.height;
                    let position = if fraction < 0.25 {
                        DropPosition::Before
                    } else if fraction > 0.75 {
                        DropPosition::After
                    } else {
                        DropPosition::Inside
                    };
                    if this.drop_target.as_ref() != Some(&(drag_id.clone(), position)) {
                        this.drop_target = Some((drag_id.clone(), position));
                        cx.notify();
                    }
                }),
            )
            .on_drop(cx.listener(move |this, drag: &NotebookDrag, window, cx| {
                let position = this
                    .drop_target
                    .take()
                    .filter(|(id, _)| id == &drop_id)
                    .map_or(DropPosition::Inside, |(_, pos)| pos);
                this.move_notebook(&drag.id, &drop_id, position, window, cx);
            }))
            .child(if has_children {
                Button::new(format!("collapse-{row_id}"))
                    .ghost()
                    .xsmall()
                    .rounded(SMALL_RADIUS)
                    .flex_shrink_0()
                    .icon(if collapsed {
                        IconName::ChevronRight
                    } else {
                        IconName::ChevronDown
                    })
                    .accessibility_label(if collapsed {
                        "Expand notebook"
                    } else {
                        "Collapse notebook"
                    })
                    .tooltip(if collapsed {
                        "Expand notebook"
                    } else {
                        "Collapse notebook"
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.collapsed.remove(&toggle) {
                            this.collapsed.insert(toggle.clone());
                        }
                        cx.notify();
                    }))
                    .into_any_element()
            } else {
                div()
                    .w(SIDEBAR_ACTION_WIDTH)
                    .flex_shrink_0()
                    .into_any_element()
            })
            .child(
                Button::new(format!("notebook-{row_id}"))
                    .custom(notebook_button)
                    .small()
                    .h_full()
                    .rounded(SMALL_RADIUS)
                    .selected(selected)
                    .min_w_0()
                    .flex_1()
                    .accessibility_label(notebook.name.clone())
                    .icon(
                        workspace_icon(icons::notebook_icon(&notebook)).text_color(if selected {
                            cx.theme().ring
                        } else {
                            cx.theme().muted_foreground
                        }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(SIDEBAR_ROW_TEXT_SIZE)
                            .child(notebook.name.clone()),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.select_notebook(Some(open_id.clone()), window, cx)
                    })),
            )
            .child(
                Button::new(format!("notebook-menu-{row_id}"))
                    .ghost()
                    .xsmall()
                    .rounded(SMALL_RADIUS)
                    .flex_shrink_0()
                    .when(!touch, |button| button.opacity(0.0))
                    .group_hover(ROW_HOVER_GROUP, |style| style.opacity(1.0))
                    .focus(|style| style.opacity(1.0))
                    .icon(IconName::Ellipsis)
                    .accessibility_label(format!("Actions for {}", notebook.name))
                    .tooltip("Notebook actions")
                    .dropdown_menu(move |menu, window, cx| {
                        let create = entity.clone();
                        let edit = entity.clone();
                        let delete = entity.clone();
                        let parent = notebook.id.clone();
                        let target = notebook.clone();
                        let removal = notebook.clone();
                        let moving = notebook.clone();
                        let move_owner = entity.clone();
                        menu.item(PopupMenuItem::new("New sub-notebook…").on_click(
                            move |_, window, cx| {
                                let _ = create.update(cx, |this, cx| {
                                    this.notebook_dialog(Some(parent.clone()), None, window, cx)
                                });
                            },
                        ))
                        .item(PopupMenuItem::new("Edit…").on_click(move |_, window, cx| {
                            let _ = edit.update(cx, |this, cx| {
                                this.notebook_dialog(None, Some(target.clone()), window, cx)
                            });
                        }))
                        .submenu("Move", window, cx, move |menu, _, cx| {
                            notebook_move_menu(menu, &moving, &move_owner, cx)
                        })
                        .separator()
                        .item(
                            PopupMenuItem::new("Delete…").on_click(move |_, window, cx| {
                                let _ = delete.update(cx, |this, cx| {
                                    this.delete_notebook(removal.clone(), window, cx)
                                });
                            }),
                        )
                    }),
            )
            .into_any_element()
    }

    fn move_notebook(
        &mut self,
        id: &str,
        target: &str,
        position: DropPosition,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = self.notebooks.iter().find(|n| n.id == target && n.id != id) else {
            return;
        };
        let parent = if position == DropPosition::Inside {
            Some(target.id.clone())
        } else {
            target.parent_id.clone()
        };
        let siblings = self
            .notebooks
            .iter()
            .filter(|n| n.parent_id == parent && n.id != id);
        let index = if position == DropPosition::Inside {
            siblings.count()
        } else {
            siblings.take_while(|n| n.id != target.id).count()
                + usize::from(position == DropPosition::After)
        };
        self.reposition_notebook(id, parent, index, window, cx);
    }

    fn reposition_notebook(
        &mut self,
        id: &str,
        parent: Option<String>,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.mutate(
            |db| db.move_notebook(id, parent.as_deref(), index),
            window,
            cx,
        ) && let Some(parent) = parent
        {
            self.collapsed.remove(&parent);
        }
    }

    pub(super) fn note_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let heading = self
            .query
            .notebook_id
            .as_ref()
            .and_then(|id| self.notebooks.iter().find(|n| &n.id == id))
            .map_or("All notes", |n| &n.name);
        let ring = cx.theme().ring;
        div()
            .id("notes-pane")
            .v_flex()
            .size_full()
            .min_h_0()
            .bg(cx.theme().colors.list)
            .border_1()
            .border_color(transparent_black())
            .focus_visible(move |style| style.border_color(ring))
            .key_context("EssaysNoteList")
            .track_focus(&self.notes_focus)
            .tab_stop(true)
            .on_action(
                cx.listener(|this, _: &NextNote, window, cx| this.step_note(true, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &PreviousNote, window, cx| this.step_note(false, window, cx)),
            )
            .child(
                div()
                    .h_flex()
                    .gap_1()
                    .pl_4()
                    .pr_3()
                    .py_3()
                    .bg(cx.theme().list_head)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(rems(0.9375))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(heading.to_owned()),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .px_2()
                            .rounded_full()
                            .bg(cx.theme().accent)
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(self.notes.len().to_string()),
                    )
                    .child(
                        Button::new("new-note")
                            .ghost()
                            .small()
                            .icon(workspace_icon(WorkspaceIcon::FilePlus))
                            .accessibility_label("New note")
                            .tooltip("New note")
                            .on_click(cx.listener(|this, _, window, cx| this.new_note(window, cx))),
                    ),
            )
            .child(
                div()
                    .v_flex()
                    .px_3()
                    .pb_2()
                    .gap_2()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        Input::new(&self.search)
                            .aria_label("Search notes")
                            .bg(theme::search_background(cx))
                            .h(SEARCH_HEIGHT)
                            .rounded(CARD_RADIUS)
                            .cleanable(true)
                            .prefix(
                                Icon::new(IconName::Search)
                                    .small()
                                    .text_color(cx.theme().muted_foreground),
                            ),
                    )
                    .when(self.query.notebook_id.is_some(), |bar| {
                        bar.child(
                            Checkbox::new("include-sub-notebooks")
                                .small()
                                .text_xs()
                                .label("Include sub-notebooks")
                                .checked(self.query.include_descendants)
                                .on_click(cx.listener(|this, &include, _, cx| {
                                    match this
                                        .service
                                        .save_settings(|s| s.include_descendants = include)
                                    {
                                        Ok(()) => {
                                            this.query.include_descendants = include;
                                            this.refresh_notes(cx);
                                        }
                                        Err(error) => this.report(error, cx),
                                    }
                                })),
                        )
                    }),
            )
            .when(self.notes.is_empty(), |pane| {
                let filtered = !self.query.search.is_empty()
                    || !self.query.tag_ids.is_empty()
                    || !self.query.status_ids.is_empty()
                    || self.query.no_status;
                pane.child(
                    div()
                        .v_flex()
                        .items_center()
                        .gap_3()
                        .px_4()
                        .py_10()
                        .text_sm()
                        .text_center()
                        .text_color(cx.theme().muted_foreground)
                        .child(
                            Icon::new(if filtered {
                                IconName::Search
                            } else {
                                IconName::FileText
                            })
                            .size_7(),
                        )
                        .child(if filtered {
                            "No notes match the current search or filters."
                        } else {
                            "No notes yet."
                        }),
                )
            })
            .when(!self.notes.is_empty(), |pane| {
                pane.child(
                    div()
                        .v_flex()
                        .relative()
                        .w_full()
                        .flex_1()
                        .min_h_0()
                        .child(
                            list(
                                self.notes_scroll.clone(),
                                cx.processor(|this, index: usize, window, cx| {
                                    this.note_row(&this.notes[index], window, cx)
                                }),
                            )
                            .w_full()
                            .pt(NOTE_CARD_GAP)
                            .flex_1()
                            .min_h_0(),
                        )
                        .vertical_scrollbar(&self.notes_scroll),
                )
            })
    }

    fn note_row(
        &self,
        note: &NoteSummary,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        const ROW_HOVER_GROUP: &str = "note-card";

        let id: SharedString = note.id.clone().into();
        let selected = self
            .note
            .as_ref()
            .is_some_and(|current| current.id == note.id);
        let title = note_title(&note.title);
        let snippet = note
            .snippet
            .chars()
            .filter(|ch| !matches!(ch, '#' | '>' | '*' | '_' | '`' | '~' | '[' | ']'))
            .collect::<String>();
        let snippet = snippet.split_whitespace().collect::<Vec<_>>().join(" ");
        let notebook = (self.query.notebook_id.as_ref() != Some(&note.notebook_id))
            .then(|| self.notebooks.iter().find(|n| n.id == note.notebook_id))
            .flatten();
        let status = self
            .statuses
            .iter()
            .find(|s| Some(&s.id) == note.status_id.as_ref());
        let updated = DateTime::<Utc>::from_timestamp_millis(note.updated_at)
            .map(|date| date.with_timezone(&Local))
            .map(|date| {
                if date.date_naive() == Local::now().date_naive() {
                    date.format("%H:%M").to_string()
                } else {
                    date.format("%x").to_string()
                }
            });
        let open = note.id.clone();
        let pin = note.id.clone();
        let pinned = note.pinned;
        let delete = note.clone();
        let hover = if selected {
            cx.theme().list_active
        } else {
            cx.theme().list_hover
        };
        let focus = self.notes_focus.clone();
        let pin_focus = window
            .use_keyed_state(format!("note-pin-focus-{id}"), cx, |_, cx| {
                cx.focus_handle()
            })
            .read(cx)
            .clone();
        let delete_focus = window
            .use_keyed_state(format!("note-delete-focus-{id}"), cx, |_, cx| {
                cx.focus_handle()
            })
            .read(cx)
            .clone();
        let show_actions = pin_focus.is_focused(window)
            || delete_focus.is_focused(window)
            || window.last_input_was_touch();
        let pin_label = if pinned { "Unpin note" } else { "Pin note" };
        let pin_color = if pinned {
            cx.theme().ring
        } else {
            cx.theme().muted_foreground
        };
        let actions = div()
            .id("note-actions")
            .h_flex()
            .flex_shrink_0()
            .opacity(if show_actions { 1.0 } else { 0.0 })
            .group_hover(ROW_HOVER_GROUP, |style| style.opacity(1.0))
            .child(
                Button::new(format!("pin-note-{id}"))
                    .ghost()
                    .xsmall()
                    .rounded(SMALL_RADIUS)
                    .track_focus(&pin_focus)
                    .selected(pinned)
                    .bg(transparent_black())
                    .icon(workspace_icon(WorkspaceIcon::Pin).text_color(pin_color))
                    .accessibility_label(pin_label)
                    .tooltip(pin_label)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.mutate(|db| db.set_note_pinned(&pin, !pinned), window, cx);
                    })),
            )
            .child(
                Button::new(format!("delete-note-{id}"))
                    .ghost()
                    .xsmall()
                    .rounded(SMALL_RADIUS)
                    .track_focus(&delete_focus)
                    .icon(
                        workspace_icon(WorkspaceIcon::Trash)
                            .text_color(cx.theme().muted_foreground),
                    )
                    .accessibility_label("Delete note")
                    .tooltip("Delete note")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.delete_note(delete.clone(), window, cx);
                    })),
            );
        let tags = self
            .tags
            .iter()
            .filter(|tag| note.tag_ids.contains(&tag.id))
            .map(|tag| tag_chip(tag, cx).flex_shrink_0())
            .collect::<Vec<_>>();
        div()
            .id(format!("note-row-{id}"))
            .w_full()
            .px(NOTE_CARD_MARGIN)
            .pb(NOTE_CARD_GAP)
            .child(
                div()
                    .id("note-row-content")
                    .group(ROW_HOVER_GROUP)
                    .relative()
                    .v_flex()
                    .w_full()
                    .min_w_0()
                    .gap(NOTE_CARD_GAP)
                    .px(NOTE_CARD_PADDING_X)
                    .py(NOTE_CARD_PADDING_Y)
                    .rounded(CARD_RADIUS)
                    .when(selected, |row| row.bg(cx.theme().list_active))
                    .hover(move |row| row.bg(hover))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        window.focus(&focus, cx);
                        this.select_note(&open, window, cx);
                    }))
                    .when(selected, |row| {
                        row.child(
                            div()
                                .absolute()
                                .left_0()
                                .top(SMALL_RADIUS)
                                .bottom(SMALL_RADIUS)
                                .w(NOTE_SELECTION_WIDTH)
                                .rounded_full()
                                .bg(cx.theme().ring),
                        )
                    })
                    .child(
                        div()
                            .h_flex()
                            .gap(NOTE_CARD_GAP)
                            .child(status_marker(status, cx).id("note-status-icon").when_some(
                                status.map(|status| status.name.clone()),
                                |marker, name| {
                                    marker.aria_label(name.clone()).tooltip(move |window, cx| {
                                        Tooltip::new(name.clone()).build(window, cx)
                                    })
                                },
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(NOTE_TITLE_SIZE)
                                    .line_height(NOTE_TITLE_LINE_HEIGHT)
                                    .text_color(cx.theme().foreground)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(title.to_owned()),
                            )
                            .child(actions),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .line_clamp(2)
                            .text_size(NOTE_SUMMARY_SIZE)
                            .line_height(NOTE_SUMMARY_LINE_HEIGHT)
                            .font_weight(FontWeight::NORMAL)
                            .text_color(cx.theme().secondary_foreground)
                            .child(if snippet.is_empty() {
                                "No content".into()
                            } else {
                                snippet
                            }),
                    )
                    .when(updated.is_some() || notebook.is_some(), |card| {
                        card.child(
                            div()
                                .h_flex()
                                .gap(NOTE_CARD_GAP)
                                .overflow_hidden()
                                .text_size(METADATA_SIZE)
                                .line_height(METADATA_LINE_HEIGHT)
                                .text_color(cx.theme().muted_foreground)
                                .when_some(updated, |row, updated| {
                                    row.child(div().flex_shrink_0().child(updated))
                                })
                                .when_some(notebook, |row, notebook| {
                                    row.child(
                                        div().min_w_0().truncate().child(notebook.name.clone()),
                                    )
                                }),
                        )
                    })
                    .when(!tags.is_empty(), |row| {
                        row.child(
                            div()
                                .h_flex()
                                .gap(NOTE_CARD_GAP)
                                .overflow_hidden()
                                .children(tags),
                        )
                    }),
            )
            .into_any_element()
    }

    pub(super) fn note_editor(
        &self,
        settings: &crate::settings::Settings,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mode = settings.view;
        let Some(note) = self.note.as_ref() else {
            let missing_notebooks = self.notebooks.is_empty();
            let can_create_note = self.query.notebook_id.is_some() && self.notes.is_empty();
            return div()
                .v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .p(EMPTY_STATE_PADDING)
                .gap(EMPTY_STATE_GAP)
                .text_color(cx.theme().muted_foreground)
                .child(
                    Icon::new(IconName::FileText)
                        .size(EMPTY_STATE_ICON_SIZE)
                        .text_color(cx.theme().foreground.alpha(EMPTY_STATE_ICON_OPACITY)),
                )
                .child(div().text_size(EMPTY_STATE_LABEL_SIZE).text_center().child(
                    if missing_notebooks {
                        "Create your first notebook"
                    } else if can_create_note {
                        "Start a note"
                    } else {
                        "Select a note"
                    },
                ))
                .when(missing_notebooks || can_create_note, |pane| {
                    let label = if missing_notebooks {
                        "New notebook…"
                    } else {
                        "New note"
                    };
                    pane.child(
                        Button::new("empty-workspace-action")
                            .primary()
                            .label(label)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if missing_notebooks {
                                    this.notebook_dialog(None, None, window, cx);
                                } else {
                                    this.new_note(window, cx);
                                }
                            })),
                    )
                })
                .into_any_element();
        };
        let (save_label, save_color) = if self.save_failed {
            ("Save failed", cx.theme().danger)
        } else if self.image_saves > 0 {
            ("Saving image…", cx.theme().muted_foreground)
        } else if self.is_dirty(cx) {
            ("Editing…", cx.theme().muted_foreground)
        } else {
            ("Saved", cx.theme().muted_foreground)
        };
        let modes = [View::Live, View::Source, View::Split, View::Preview];
        let mode_index = modes.iter().position(|value| *value == mode).unwrap_or(2);
        let mode_tabs = TabBar::new("editor-view")
            .segmented()
            .small()
            .children(
                [
                    ("Live preview", WorkspaceIcon::Sparkles),
                    ("Source", WorkspaceIcon::FileText),
                    ("Split", WorkspaceIcon::Columns2),
                    ("Preview", WorkspaceIcon::Eye),
                ]
                .map(|(label, icon)| {
                    Tab::new().aria_label(label).child(
                        div()
                            .id(label)
                            .h_flex()
                            .tooltip(move |window, cx| Tooltip::new(label).build(window, cx))
                            .child(workspace_icon(icon)),
                    )
                }),
            )
            .selected_index(mode_index)
            .last_empty_space(div())
            .on_click(cx.listener(move |this, index: &usize, window, cx| {
                if let Some(mode) = modes.get(*index) {
                    this.set_mode(*mode, window, cx);
                }
            }));
        let preview = || {
            let markdown = self.editor.read(cx).value();
            div()
                .h_flex()
                .justify_center()
                .size_full()
                .min_w_0()
                .min_h_0()
                .px_3()
                .pt_4()
                .when(mode == View::Preview, |pane| pane.px_6())
                .child(
                    super::theme::style_markdown_preview(
                        TextView::markdown(format!("preview-{}", note.id), markdown).image_source(
                            {
                                let settings = settings.image_storage.clone();
                                let data = self.service.profile_dir().to_owned();
                                move |uri| settings.image_source(&data, uri)
                            },
                        ),
                        &settings.markdown,
                        cx,
                    )
                    .scrollable(true)
                    .size_full()
                    .max_w(rems(46.))
                    .on_link_click(|url, _, _, cx| {
                        if url.starts_with("https://")
                            || url.starts_with("http://")
                            || url.starts_with("mailto:")
                        {
                            cx.open_url(url);
                        }
                    }),
                )
        };
        let image_storage = settings.image_storage.clone();
        let profile_dir = self.service.profile_dir().to_owned();
        let live_editor = self.live_editor.clone();
        let table_rows = self.live_preview.table_rows();
        let graphics = self.live_preview.graphics();
        let code_toolbars = self.live_preview.code_toolbars();
        let source = || {
            div()
                .v_flex()
                .size_full()
                .min_w_0()
                .min_h_0()
                .capture_action(cx.listener(|this, _: &Paste, window, cx| {
                    this.paste_image(this.editor.clone(), window, cx);
                }))
                .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    if this.service.settings().auto_close_brackets {
                        super::markdown_edit::complete_fence(&this.editor, event, window, cx);
                    }
                }))
                .child(
                    div().flex_1().min_h_0().px_3().pt_2().child(
                        super::theme::style_markdown_editor(
                            Editor::new(&self.editor)
                                .size_full()
                                .appearance(false)
                                .aria_label("Markdown source"),
                            &settings.markdown,
                        ),
                    ),
                )
        };
        let body = match mode {
            View::Live => div()
                .size_full()
                .min_w_0()
                .min_h_0()
                .px_3()
                .pt_2()
                .capture_action(cx.listener(|this, _: &Paste, window, cx| {
                    this.paste_image(this.live_editor.clone(), window, cx);
                }))
                .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    if this.service.settings().auto_close_brackets {
                        super::markdown_edit::complete_fence(&this.live_editor, event, window, cx);
                    }
                }))
                .child(
                    div()
                        .relative()
                        .size_full()
                        .children(self.live_preview.viewport_overlay(&self.live_editor))
                        .child(super::theme::style_markdown_editor(
                            Textarea::new(&self.live_editor)
                                .size_full()
                                .h(relative(1.))
                                .appearance(false)
                                .aria_label("Markdown live preview")
                                .token(move |token, window, cx| {
                                    let label = token.token().id();
                                    let widget = match label.as_ref() {
                                        "hide" => div().size(px(0.)),
                                        "code-toolbar" => {
                                            let mut row = div().flex().items_center().justify_end()
                                                .w((token.available_width() - px(24.)).max(px(0.)))
                                                .h(token.line_height());
                                            if let Some(toolbar) = code_toolbars.get(&token.range().start) {
                                                row = row.child(super::theme::code_toolbar(toolbar.language.clone(), toolbar.code.clone(), cx));
                                            }
                                            row
                                        }
                                        "comment-gap-1" | "comment-gap-2" => {
                                            let text = window.text_style();
                                            let font = window.text_system().resolve_font(&text.font());
                                            let space = window.text_system().layout_width(font, text.font_size.to_pixels(window.rem_size()), ' ');
                                            let padding = if label.as_ref() == "comment-gap-1" { space } else { space * 2. };
                                            let theme = super::theme::markdown_code_theme(cx.theme().is_dark());
                                            div().pl(padding)
                                                .text_color(theme.style("comment").and_then(|style| style.color).unwrap_or(cx.theme().muted_foreground))
                                                .child(token.token().text().clone())
                                        }
                                        "rule" => div()
                                            .w(token.available_width())
                                            .h(px(1.))
                                            .bg(cx.theme().border),
                                        "graphic" => {
                                            let start = token.range().start;
                                            let index = graphics.partition_point(|block| block.end() <= start);
                                            let rendered = graphics.get(index)
                                                .filter(|block| block.start() <= start && start < block.end())
                                                .and_then(|block| block.image(window, cx));
                                            div()
                                                .w((token.available_width() - px(8.)).max(px(0.)))
                                                .h(token.line_height())
                                                .truncate()
                                                .when(rendered.is_none(), |row| row.child(token.token().text().clone()))
                                        }
                                        "table" => {
                                            let width = (token.available_width() - px(8.)).max(px(0.));
                                            let mut row = div().flex().w(width).h(token.line_height())
                                                .border_b_1().border_color(cx.theme().border);
                                            if let Some(data) = table_rows.get(&token.range().start) {
                                                let cell_width = width / data.cells.len().max(1) as f32;
                                                row = row
                                                    .when(data.header, |row| row.bg(cx.theme().muted).font_weight(FontWeight::BOLD))
                                                    .children(data.cells.iter().zip(data.alignment.iter()).map(|(cell, align)| {
                                                        div().w(cell_width).flex_none().px_2()
                                                            .border_l_1().border_color(cx.theme().border)
                                                            .truncate()
                                                            .when(matches!(align, markdown::mdast::AlignKind::Center), |cell| cell.text_center())
                                                            .when(matches!(align, markdown::mdast::AlignKind::Right), |cell| cell.text_right())
                                                            .child(cell.clone())
                                                    }));
                                            }
                                            row
                                        }
                                        "☐" | "☑" => div()
                                            .flex()
                                            .items_center()
                                            .h(token.line_height())
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .size(px(16.))
                                                    .rounded(px(3.))
                                                    .border_1()
                                                    .border_color(cx.theme().foreground)
                                                    .when(label.as_ref() == "☑", |box_| {
                                                        box_.child(
                                                            Icon::new(IconName::Check)
                                                                .size(px(12.)),
                                                        )
                                                    }),
                                            ),
                                        label if let Some(uri) = label.strip_prefix("image:") => {
                                            div().size(token.line_height()).child(
                                                img(image_storage.image_source(
                                                    &profile_dir,
                                                    &uri.to_owned().into(),
                                                ))
                                                .size_full()
                                                .object_fit(ObjectFit::Contain),
                                            )
                                        }
                                        _ => div().child(label.clone()),
                                    };
                                    super::live_preview::interactive_token(widget, token, &live_editor)
                                }),
                            &settings.markdown,
                        )),
                )
                .into_any_element(),
            View::Source => source().into_any_element(),
            View::Split => h_resizable("markdown-split")
                .child(
                    resizable_panel()
                        .size_range(px(110.)..px(f32::MAX))
                        .child(source()),
                )
                .child(
                    resizable_panel()
                        .size_range(px(110.)..px(f32::MAX))
                        .child(preview()),
                )
                .into_any_element(),
            View::Preview => preview().into_any_element(),
        };
        div()
            .v_flex()
            .size_full()
            .min_h_0()
            .child(
                div()
                    .v_flex()
                    .gap_2()
                    .px_4()
                    .pt_3()
                    .pb_2()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        div()
                            .h_flex()
                            .min_h_10()
                            .gap_2()
                            .child(div().flex_1().min_w_0().child(if mode == View::Preview {
                                div()
                                    .truncate()
                                    .px_1()
                                    .text_2xl()
                                    .font_weight(FontWeight::BOLD)
                                    .child(note_title(&self.title.read(cx).value()).to_owned())
                                    .into_any_element()
                            } else {
                                Input::new(&self.title)
                                    .large()
                                    .appearance(false)
                                    .px_1()
                                    .text_2xl()
                                    .font_weight(FontWeight::BOLD)
                                    .aria_label("Note title")
                                    .into_any_element()
                            }))
                            .child(
                                Button::new("save-note")
                                    .ghost()
                                    .small()
                                    .flex_shrink_0()
                                    .label(save_label)
                                    .text_color(save_color)
                                    .tooltip("Save now")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.flush(cx);
                                    })),
                            )
                            .child(div().flex_shrink_0().child(mode_tabs)),
                    )
                    .child(
                        div()
                            .h_flex()
                            .gap_2()
                            .flex_wrap()
                            .child(self.status_menu(note, cx))
                            .children(
                                self.tags
                                    .iter()
                                    .filter(|tag| note.tag_ids.contains(&tag.id))
                                    .map(|tag| tag_chip(tag, cx)),
                            )
                            .child(self.tag_menu(note, cx)),
                    ),
            )
            .child(div().flex_1().min_h_0().overflow_hidden().child(body))
            .into_any_element()
    }

    fn status_menu(&self, note: &Note, cx: &Context<Self>) -> impl IntoElement {
        let statuses = self.statuses.clone();
        let status_id = note.status_id.clone();
        let note = note.id.clone();
        let owner = cx.entity().downgrade();
        let status = statuses.iter().find(|s| Some(&s.id) == status_id.as_ref());
        let label = status.map_or("No status", |s| &s.name);
        Button::new("note-status")
            .small()
            .secondary()
            .max_w(rems(10.))
            .accessibility_label(label.to_owned())
            .child(
                div()
                    .h_flex()
                    .gap_2()
                    .min_w_0()
                    .child(status_marker(status, cx))
                    .child(div().truncate().child(label.to_owned()))
                    .child(
                        Icon::new(IconName::ChevronDown)
                            .xsmall()
                            .text_color(cx.theme().muted_foreground),
                    ),
            )
            .dropdown_menu(move |menu, _, _| {
                std::iter::once((None, "No status".to_owned()))
                    .chain(
                        statuses
                            .iter()
                            .map(|s| (Some(s.id.clone()), s.name.clone())),
                    )
                    .fold(menu, |menu, (id, label)| {
                        let note = note.clone();
                        let owner = owner.clone();
                        menu.item(PopupMenuItem::new(label).checked(id == status_id).on_click(
                            move |_, window, cx| {
                                let _ = owner.update(cx, |this, cx| {
                                    this.mutate(
                                        |db| db.set_note_status(&note, id.as_deref()),
                                        window,
                                        cx,
                                    );
                                });
                            },
                        ))
                    })
            })
    }

    fn tag_menu(&self, note: &Note, cx: &Context<Self>) -> impl IntoElement {
        let tags = self.tags.clone();
        let selected = note.tag_ids.clone();
        let note = note.id.clone();
        let owner = cx.entity().downgrade();
        Button::new("note-tags")
            .small()
            .ghost()
            .icon(workspace_icon(WorkspaceIcon::Tag))
            .label("Add tag…")
            .text_color(cx.theme().muted_foreground)
            .dropdown_menu(move |menu, _, _| {
                let mut menu = menu;
                for tag in &tags {
                    let owner = owner.clone();
                    let id = tag.id.clone();
                    let note = note.clone();
                    menu = menu.item(
                        PopupMenuItem::new(tag.name.clone())
                            .checked(selected.contains(&id))
                            .on_click(move |_, window, cx| {
                                let _ = owner.update(cx, |this, cx| {
                                    this.mutate(
                                        |db| {
                                            let mut ids = db.get_note(&note)?.tag_ids;
                                            toggle_id(&mut ids, &id);
                                            db.set_note_tags(&note, &ids)
                                        },
                                        window,
                                        cx,
                                    );
                                });
                            }),
                    );
                }
                let owner = owner.clone();
                let note = note.clone();
                menu.separator()
                    .item(
                        PopupMenuItem::new("New tag…").on_click(move |_, window, cx| {
                            let _ = owner.update(cx, |this, cx| {
                                this.metadata_dialog(
                                    super::dialogs::Metadata::Tag,
                                    None,
                                    Some(note.clone()),
                                    window,
                                    cx,
                                )
                            });
                        }),
                    )
            })
    }
}

fn workspace_icon(icon: WorkspaceIcon) -> Icon {
    Icon::new(icon).small()
}

fn section_heading(label: &'static str, cx: &App) -> Div {
    div()
        .flex_1()
        .text_size(METADATA_SIZE)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(cx.theme().muted_foreground)
        .child(label)
}

fn filter_section() -> Div {
    div()
        .v_flex()
        .flex_shrink_0()
        .mt(SIDEBAR_SECTION_GAP)
        .gap(SIDEBAR_ROW_GAP)
}

fn filter_row(
    id: String,
    name: &str,
    marker: impl IntoElement,
    count: Option<i64>,
    selected: bool,
    cx: &App,
) -> Button {
    Button::new(id)
        .ghost()
        .small()
        .h(SIDEBAR_ROW_HEIGHT)
        .rounded(SMALL_RADIUS)
        .w_full()
        .selected(selected)
        .text_color(cx.theme().secondary_foreground)
        .when(selected, |row| {
            row.bg(cx.theme().sidebar_accent)
                .text_color(cx.theme().sidebar_accent_foreground)
        })
        .child(
            div()
                .h_flex()
                .flex_1()
                .min_w_0()
                .gap(SIDEBAR_INSET)
                .text_size(SIDEBAR_ROW_TEXT_SIZE)
                .child(
                    div()
                        .h_flex()
                        .justify_center()
                        .w_4()
                        .flex_shrink_0()
                        .child(marker),
                )
                .child(div().flex_1().min_w_0().truncate().child(name.to_owned()))
                .when_some(count, |row, count| {
                    row.child(
                        div()
                            .flex_shrink_0()
                            .text_right()
                            .text_size(SIDEBAR_COUNT_SIZE)
                            .text_color(cx.theme().muted_foreground)
                            .child(count.to_string()),
                    )
                }),
        )
}

fn status_marker(status: Option<&Status>, cx: &App) -> Div {
    div()
        .h_flex()
        .w_4()
        .flex_shrink_0()
        .justify_center()
        .when_some(status, |marker, status| {
            let color =
                theme::status_color(&status.color, cx).unwrap_or(cx.theme().muted_foreground);
            marker.child(
                workspace_icon(icons::status_icon(&status.id, status.icon.as_deref()))
                    .text_color(color),
            )
        })
}

fn tag_chip(tag: &Tag, cx: &App) -> Div {
    let color = theme::tag_color(&tag.color, cx);
    div()
        .h_flex()
        .h(TAG_HEIGHT)
        .min_w_0()
        .max_w(TAG_MAX_WIDTH)
        .rounded_full()
        .bg(color.opacity(TAG_FILL_OPACITY))
        .px(TAG_PADDING)
        .text_size(METADATA_SIZE)
        .line_height(METADATA_LINE_HEIGHT)
        .text_color(color)
        .child(div().min_w_0().truncate().child(tag.name.clone()))
}

fn notebook_move_menu(
    mut menu: PopupMenu,
    notebook: &Notebook,
    owner: &WeakEntity<Workspace>,
    cx: &App,
) -> PopupMenu {
    let Some(view) = owner.upgrade() else {
        return menu;
    };
    let notebooks = &view.read(cx).notebooks;
    let siblings: Vec<_> = notebooks
        .iter()
        .filter(|item| item.parent_id == notebook.parent_id)
        .collect();
    if let Some(index) = siblings.iter().position(|item| item.id == notebook.id) {
        let previous = index
            .checked_sub(1)
            .and_then(|previous| siblings.get(previous));
        let next = siblings.get(index + 1);
        for (label, neighbor, position) in [
            ("Move up", previous, DropPosition::Before),
            ("Move down", next, DropPosition::After),
        ] {
            let Some(target) = neighbor.map(|item| item.id.clone()) else {
                continue;
            };
            menu = menu.item(move_item(
                label,
                notebook.id.clone(),
                target,
                position,
                owner.clone(),
            ));
        }
    }
    if notebook.parent_id.is_some() {
        let id = notebook.id.clone();
        let owner = owner.clone();
        menu = menu.item(
            PopupMenuItem::new("Move to top level").on_click(move |_, window, cx| {
                let _ = owner.update(cx, |view, cx| {
                    let end = view
                        .notebooks
                        .iter()
                        .filter(|item| item.parent_id.is_none())
                        .count();
                    view.reposition_notebook(&id, None, end, window, cx);
                });
            }),
        );
    }
    let mut excluded = HashSet::from([notebook.id.as_str()]);
    let mut children = std::collections::HashMap::<&str, Vec<&str>>::new();
    for item in notebooks {
        if let Some(parent) = item.parent_id.as_deref() {
            children.entry(parent).or_default().push(&item.id);
        }
    }
    let mut pending = vec![notebook.id.as_str()];
    while let Some(parent) = pending.pop() {
        for id in children.get(parent).into_iter().flatten() {
            if excluded.insert(id) {
                pending.push(id);
            }
        }
    }
    let destinations = notebooks.iter().filter(|item| {
        notebook.parent_id.as_ref() != Some(&item.id) && !excluded.contains(item.id.as_str())
    });
    for target in destinations {
        menu = menu.item(move_item(
            format!("Move into {}", target.name),
            notebook.id.clone(),
            target.id.clone(),
            DropPosition::Inside,
            owner.clone(),
        ));
    }
    menu
}

fn move_item(
    label: impl Into<SharedString>,
    id: String,
    target: String,
    position: DropPosition,
    owner: WeakEntity<Workspace>,
) -> PopupMenuItem {
    PopupMenuItem::new(label).on_click(move |_, window, cx| {
        let _ = owner.update(cx, |view, cx| {
            view.move_notebook(&id, &target, position, window, cx);
        });
    })
}

fn toggle_id(ids: &mut Vec<String>, id: &str) {
    if let Some(index) = ids.iter().position(|value| value == id) {
        ids.remove(index);
    } else {
        ids.push(id.to_owned());
    }
}

pub(super) fn note_title(title: &str) -> &str {
    if title.trim().is_empty() {
        "Untitled"
    } else {
        title
    }
}
