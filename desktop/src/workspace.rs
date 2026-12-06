mod dialogs;
mod icons;
mod live_preview;
mod markdown_edit;
mod panes;
mod theme;

use crate::{
    service::{Result, Service},
    settings::{Appearance, View},
    updates,
};
use essays_core::{
    note::{Note, NoteSummary},
    notebook::Notebook,
    query::NoteQuery,
    status::Status,
    tag::Tag,
};
use gpui_kit::{
    base::input::InputEditsEvent,
    component::{
        ActiveTheme, StyledExt, WindowExt,
        button::{Button, ButtonVariants},
        input::{EditorState, InputEvent, InputState, TextareaState},
        notification::Notification,
        resizable::{ResizableState, h_resizable, resizable_panel},
    },
    prelude::FluentBuilder,
    *,
};
use std::{collections::HashSet, sync::Arc, time::Duration};
use tokio::runtime::Handle;

pub(crate) fn graphic_worker() -> bool {
    live_preview::LivePreview::graphic_worker()
}

actions!(
    essays,
    [
        NewNote,
        FindNotes,
        SaveNote,
        LiveView,
        SourceView,
        SplitView,
        PreviewView,
        OpenSettings,
        Help,
        Quit,
        NextNote,
        PreviousNote
    ]
);

pub fn bind_keys(cx: &mut App) {
    macro_rules! shortcut {
        ($key:literal) => {
            if cfg!(target_os = "macos") {
                concat!("cmd-", $key)
            } else {
                concat!("ctrl-", $key)
            }
        };
    }
    cx.bind_keys([
        KeyBinding::new(shortcut!("n"), NewNote, Some("Essays")),
        KeyBinding::new(shortcut!("f"), FindNotes, Some("Essays")),
        KeyBinding::new(shortcut!("s"), SaveNote, Some("Essays")),
        KeyBinding::new(shortcut!("1"), LiveView, Some("Essays")),
        KeyBinding::new(shortcut!("2"), SourceView, Some("Essays")),
        KeyBinding::new(shortcut!("3"), SplitView, Some("Essays")),
        KeyBinding::new(shortcut!("4"), PreviewView, Some("Essays")),
        KeyBinding::new(shortcut!(","), OpenSettings, Some("Essays")),
        KeyBinding::new(shortcut!("/"), Help, Some("Essays")),
        KeyBinding::new(shortcut!("q"), Quit, None),
        KeyBinding::new("down", NextNote, Some("EssaysNoteList")),
        KeyBinding::new("up", PreviousNote, Some("EssaysNoteList")),
    ]);
    markdown_edit::register_brackets(cx);
    theme::register_code_highlighting();
}

pub struct Workspace {
    service: Arc<Service>,
    runtime: Handle,
    query: NoteQuery,
    notebooks: Vec<Notebook>,
    notes: Vec<NoteSummary>,
    statuses: Vec<Status>,
    tags: Vec<Tag>,
    collapsed: HashSet<String>,
    drop_target: Option<(String, panes::DropPosition)>,
    search: Entity<InputState>,
    search_task: Option<Task<()>>,
    workspace_focus: FocusHandle,
    notes_focus: FocusHandle,
    notes_scroll: ListState,
    title: Entity<InputState>,
    editor: Entity<EditorState>,
    live_editor: Entity<TextareaState>,
    live_preview: live_preview::LivePreview,
    image_saves: usize,
    note: Option<Note>,
    save_task: Option<Task<()>>,
    save_failed: bool,
    panels: Entity<ResizableState>,
    syncing: bool,
    update_task: Option<UpdateTask>,
    update: Option<updates::Update>,
    message: Option<(bool, SharedString)>,
    _subscriptions: Vec<Subscription>,
}

impl Workspace {
    pub fn new(
        service: Arc<Service>,
        runtime: Handle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let settings = service.settings();
        apply_appearance(settings.appearance, window, cx);
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search notes"));
        let title = cx.new(|cx| InputState::new(window, cx).placeholder("Untitled"));
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("markdown")
                .soft_wrap(true)
                .line_number(false)
                .auto_close(settings.auto_close_brackets)
        });
        let live_editor = cx.new(|cx| {
            TextareaState::new(window, cx).tab_size(gpui_kit::base::input::TabSize {
                tab_size: 4,
                hard_tabs: false,
            })
        });
        let subscriptions = vec![
            cx.subscribe_in(&search, window, |this, _, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.search_changed(cx);
                }
            }),
            cx.subscribe_in(&title, window, |this, _, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.edited(cx);
                }
            }),
            cx.subscribe_in(&editor, window, |this, _, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.edited(cx);
                }
            }),
            cx.subscribe(&live_editor, |this, editor, event: &InputEditsEvent, cx| {
                this.live_preview.document_edited(event.edits());
                editor.update(cx, |_, cx| cx.notify());
            }),
            cx.subscribe_in(&live_editor, window, |this, _, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.edited(cx);
                }
            }),
            cx.observe_in(&live_editor, window, |this, editor, window, cx| {
                if this.service.settings().view == View::Live {
                    let preview_changed =
                        editor.update(cx, |state, cx| this.live_preview.update(state, window, cx));
                    if preview_changed {
                        cx.notify();
                    }
                }
            }),
            cx.observe_window_appearance(window, |this, window, cx| {
                apply_appearance(this.service.settings().appearance, window, cx);
                this.live_editor.update(cx, |_, cx| cx.notify());
            }),
        ];
        let mut this = Self {
            service,
            runtime,
            query: NoteQuery {
                include_descendants: settings.include_descendants,
                ..Default::default()
            },
            notebooks: Vec::new(),
            notes: Vec::new(),
            tags: Vec::new(),
            statuses: Vec::new(),
            collapsed: HashSet::new(),
            drop_target: None,
            search,
            search_task: None,
            workspace_focus: cx.focus_handle(),
            notes_focus: cx.focus_handle(),
            notes_scroll: ListState::new(0, ListAlignment::Top, theme::NOTE_LIST_OVERDRAW),
            title,
            editor,
            live_editor,
            live_preview: live_preview::LivePreview::default(),
            image_saves: 0,
            note: None,
            save_task: None,
            save_failed: false,
            panels: cx.new(|_| ResizableState::default()),
            syncing: false,
            update_task: None,
            update: None,
            message: None,
            _subscriptions: subscriptions,
        };
        this.refresh(window, cx);
        this.search
            .update(cx, |search, cx| search.focus(window, cx));
        if settings.auto_check_updates
            && !cfg!(debug_assertions)
            && !cx.global::<UpdateSession>().checked
        {
            cx.global_mut::<UpdateSession>().checked = true;
            let timer = cx.background_executor().timer(Duration::from_secs(3));
            cx.spawn_in(window, async move |view, cx| {
                timer.await;
                let _ =
                    view.update_in(cx, |view, window, cx| view.check_updates(false, window, cx));
            })
            .detach();
        }
        this
    }

    pub fn report(&mut self, error: String, cx: &mut Context<Self>) {
        self.message = Some((true, error.into()));
        cx.notify();
    }

    fn notice(&mut self, message: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.message = Some((false, message.into()));
        cx.notify();
    }

    fn loaded_note(&mut self, note: Option<Note>, window: &mut Window, cx: &mut Context<Self>) {
        self.save_task = None;
        self.save_failed = false;
        self.title.update(cx, |input, cx| {
            input.set_value(note.as_ref().map_or("", |n| n.title.as_str()), window, cx);
        });
        self.editor.update(cx, |editor, cx| {
            editor.set_value(note.as_ref().map_or("", |n| n.body_md.as_str()), window, cx);
        });
        self.live_preview.invalidate();
        self.live_editor.update(cx, |editor, cx| {
            editor.set_value(note.as_ref().map_or("", |n| n.body_md.as_str()), window, cx);
        });
        if note.is_none() && self.note.is_some() {
            window.focus(&self.notes_focus, cx);
        }
        self.note = note;
        cx.notify();
    }

    fn search_changed(&mut self, cx: &mut Context<Self>) {
        let timer = cx.background_executor().timer(Duration::from_millis(180));
        self.search_task = Some(cx.spawn(async move |view, cx| {
            timer.await;
            let Ok((service, query)) = view.update(cx, |view, cx| {
                view.query.search = view.search.read(cx).value().to_string();
                (view.service.clone(), view.query.clone())
            }) else {
                return;
            };
            let result = cx
                .background_executor()
                .spawn(async move { service.db(|db| db.query_notes(&query)) })
                .await;
            let _ = view.update(cx, |view, cx| view.set_notes(result, cx));
        }));
    }

    fn set_notes(&mut self, result: Result<Vec<NoteSummary>>, cx: &mut Context<Self>) {
        match result {
            Ok(notes) => {
                if self.notes.len() != notes.len() {
                    let top = self.notes_scroll.logical_scroll_top();
                    self.notes_scroll.reset(notes.len());
                    self.notes_scroll.scroll_to(ListOffset {
                        item_ix: top.item_ix.min(notes.len()),
                        ..top
                    });
                }
                self.notes_scroll.remeasure_items(0..notes.len());
                self.notes = notes;
            }
            Err(error) => self.report(error, cx),
        }
        cx.notify();
    }

    fn refresh_notes(&mut self, cx: &mut Context<Self>) {
        self.search_task = None;
        self.query.search = self.search.read(cx).value().to_string();
        self.set_notes(self.service.db(|db| db.query_notes(&self.query)), cx);
    }

    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let data = self
            .service
            .db(|db| Ok((db.list_notebooks()?, db.list_statuses()?, db.list_tags()?)));
        match data {
            Ok((notebooks, statuses, tags)) => {
                self.notebooks = notebooks;
                self.statuses = statuses;
                self.tags = tags;
            }
            Err(error) => return self.report(error, cx),
        }
        if self
            .query
            .notebook_id
            .as_ref()
            .is_some_and(|id| !self.notebooks.iter().any(|n| &n.id == id))
        {
            self.query.notebook_id = None;
        }
        self.query
            .status_ids
            .retain(|id| self.statuses.iter().any(|s| &s.id == id));
        self.query
            .tag_ids
            .retain(|id| self.tags.iter().any(|t| &t.id == id));
        self.refresh_notes(cx);
        self.refresh_open_note(window, cx);
    }

    fn refresh_open_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(note) = self.note.as_ref() else {
            return;
        };
        let dirty = self.is_dirty(cx);
        let current = self.service.db(|db| match db.get_note(&note.id) {
            Ok(note) => Ok(Some(note)),
            Err(essays_core::Error::NotFound(_)) => Ok(None),
            Err(error) => Err(error),
        });
        match current {
            Ok(Some(current))
                if !dirty && (current.title != note.title || current.body_md != note.body_md) =>
            {
                self.loaded_note(Some(current), window, cx);
            }
            Ok(Some(mut current)) => {
                if dirty {
                    current.title.clone_from(&note.title);
                    current.body_md.clone_from(&note.body_md);
                }
                self.note = Some(current);
                cx.notify();
            }
            Ok(None) if !dirty => self.loaded_note(None, window, cx),
            Ok(None) => self.report(
                "This note was deleted during synchronization. Copy your draft before closing it."
                    .into(),
                cx,
            ),
            Err(error) => self.report(error, cx),
        }
    }

    pub fn refresh_after_sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh(window, cx);
    }

    fn mutate(
        &mut self,
        operation: impl FnOnce(&essays_core::Db) -> essays_core::Result<()>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match self.service.db(operation) {
            Ok(()) => {
                self.refresh(window, cx);
                true
            }
            Err(error) => {
                self.report(error, cx);
                false
            }
        }
    }

    fn new_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(notebook) = self.query.notebook_id.clone() else {
            self.report("Select a notebook to create a note in it.".into(), cx);
            return;
        };
        if !self.flush(cx) {
            return;
        }
        match self.service.db(|db| db.create_note(&notebook)) {
            Ok(note) => {
                self.query.status_ids.clear();
                self.query.tag_ids.clear();
                self.query.no_status = false;
                self.search
                    .update(cx, |input, cx| input.set_value("", window, cx));
                self.loaded_note(Some(note), window, cx);
                self.refresh(window, cx);
                if self.service.settings().view == View::Preview {
                    self.set_mode(View::Split, window, cx);
                }
                self.title.update(cx, |input, cx| input.focus(window, cx));
            }
            Err(error) => self.report(error, cx),
        }
    }

    fn select_notebook(&mut self, id: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if self.query.notebook_id == id || !self.flush(cx) {
            return;
        }
        self.query.notebook_id = id;
        self.loaded_note(None, window, cx);
        self.refresh_notes(cx);
    }

    fn select_note(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.note.as_ref().is_some_and(|note| note.id == id) || !self.flush(cx) {
            return;
        }
        match self.service.db(|db| db.get_note(id)) {
            Ok(note) => self.loaded_note(Some(note), window, cx),
            Err(error) => self.report(error, cx),
        }
    }

    fn step_note(&mut self, next: bool, window: &mut Window, cx: &mut Context<Self>) {
        let selected = self
            .note
            .as_ref()
            .and_then(|note| self.notes.iter().position(|n| n.id == note.id));
        let index = if next {
            selected.map_or(0, |index| index + 1)
        } else {
            selected.map_or(0, |index| index.saturating_sub(1))
        };
        if let Some(id) = self.notes.get(index).map(|note| note.id.clone()) {
            self.select_note(&id, window, cx);
            self.notes_scroll.scroll_to(ListOffset {
                item_ix: index,
                ..ListOffset::default()
            });
        }
    }

    fn is_dirty(&self, cx: &App) -> bool {
        self.note.as_ref().is_some_and(|note| {
            self.title.read(cx).value().as_ref() != note.title
                || self.body_text(cx).slice(..) != note.body_md.as_str()
        })
    }

    fn body_text<'a>(&self, cx: &'a App) -> &'a gpui_kit::base::input::Rope {
        if self.service.settings().view == View::Live {
            self.live_editor.read(cx).text()
        } else {
            self.editor.read(cx).text()
        }
    }

    fn edited(&mut self, cx: &mut Context<Self>) {
        let timer = cx.background_executor().timer(Duration::from_millis(600));
        self.save_task = Some(cx.spawn(async move |view, cx| {
            timer.await;
            let _ = view.update(cx, |view, cx| {
                view.save_draft(cx);
            });
        }));
        cx.notify();
    }

    pub fn flush(&mut self, cx: &mut Context<Self>) -> bool {
        self.save_task = None;
        self.save_draft(cx)
    }

    fn save_draft(&mut self, cx: &mut Context<Self>) -> bool {
        let body = self.body_text(cx).to_string();
        let Some(note) = self.note.as_mut() else {
            return true;
        };
        let title = self.title.read(cx).value();
        if title.as_ref() == note.title && body == note.body_md {
            if self.save_failed {
                self.message = None;
            }
            self.save_failed = false;
            cx.notify();
            return true;
        }
        match self
            .service
            .db(|db| db.update_note(&note.id, &title, &body))
        {
            Ok(at) => {
                note.title = title.to_string();
                note.body_md = body;
                note.updated_at = at;
                if self.save_failed {
                    self.message = None;
                }
                self.save_failed = false;
                self.refresh_notes(cx);
                true
            }
            Err(error) => {
                self.save_failed = true;
                self.report(format!("Couldn’t save the note. {error}"), cx);
                false
            }
        }
    }

    fn set_mode(&mut self, mode: View, window: &mut Window, cx: &mut Context<Self>) {
        let previous = self.service.settings().view;
        if let Err(error) = self.service.save_settings(|s| s.view = mode) {
            self.report(error, cx);
            return;
        }
        if self.note.is_some() {
            if previous == View::Live && mode != View::Live {
                let from = self.live_editor.read(cx);
                let (body, selection, reversed) = (
                    from.value(),
                    from.selected_range(),
                    from.is_selection_reversed(),
                );
                self.editor.update(cx, |editor, cx| {
                    if editor.text().slice(..) != body.as_ref() {
                        editor.set_value(body, window, cx);
                    }
                    editor.set_selected_range_with_direction(selection, reversed, cx);
                });
            } else if previous != View::Live && mode == View::Live {
                let from = self.editor.read(cx);
                let (body, selection, reversed) = (
                    from.value(),
                    from.selected_range(),
                    from.is_selection_reversed(),
                );
                self.live_preview.invalidate();
                self.live_editor.update(cx, |editor, cx| {
                    if editor.text().slice(..) != body.as_ref() {
                        editor.set_value(body, window, cx);
                    } else {
                        // The incoming source selection may be inside a previously hidden marker.
                        let _ =
                            editor.set_tokens(gpui_kit::base::input::InputContent::new(body), cx);
                    }
                    editor.set_selected_range_with_direction(selection, reversed, cx);
                    cx.notify();
                });
            }
            if mode == View::Preview {
                window.focus(&self.workspace_focus, cx);
            } else if mode == View::Live {
                self.live_editor
                    .update(cx, |editor, cx| editor.focus(window, cx));
            } else {
                self.editor
                    .update(cx, |editor, cx| editor.focus(window, cx));
            }
        }
        cx.notify();
    }

    fn sync_now(&mut self, cx: &mut Context<Self>) {
        if self.syncing || !self.flush(cx) {
            return;
        }
        self.syncing = true;
        self.notice("Syncing…", cx);
        let service = self.service.clone();
        let run = self.runtime.spawn(async move { service.sync().await });
        cx.spawn(async move |view, cx| {
            let result = run
                .await
                .map_err(|e| e.to_string())
                .and_then(|result| result);
            cx.update(|cx| {
                let _ = view.update(cx, |view, cx| {
                    view.syncing = false;
                    match result {
                        Ok(report) => view.notice(
                            format!(
                                "Synced · {} downloaded · {} uploaded",
                                report.pulled, report.pushed
                            ),
                            cx,
                        ),
                        Err(error) => view.report(format!("Sync failed. {error}"), cx),
                    }
                });
                crate::desktop::refresh_open_workspace(cx);
            });
        })
        .detach();
    }

    fn check_updates(&mut self, manual: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.update_task.is_some() {
            return;
        }
        let settings = self.service.settings();
        if !manual && !settings.auto_check_updates {
            return;
        }
        self.update_task = Some(UpdateTask::Checking);
        cx.notify();
        let check = self.runtime.spawn(updates::check());
        cx.spawn_in(window, async move |view, cx| {
            let result = check
                .await
                .map_err(|e| e.to_string())
                .and_then(|result| result);
            let _ = view.update_in(cx, |view, window, cx| {
                view.update_task = None;
                match result {
                    Ok(Some(update)) => {
                        let was_dismissed = view.service.settings().dismissed_version.as_deref()
                            == Some(&update.version().to_string());
                        view.update = Some(update);
                        if manual || !was_dismissed {
                            view.update_dialog(window, cx);
                        }
                    }
                    Ok(None) if manual => {
                        window.push_notification(Notification::info("Essays is up to date."), cx);
                    }
                    Err(error) if manual => {
                        window.push_notification(
                            Notification::error(format!("Couldn’t check for updates. {error}")),
                            cx,
                        );
                    }
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn install_update(
        &mut self,
        update: updates::Update,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.update_task.is_some() {
            return;
        }
        self.update_task = Some(UpdateTask::Preparing);
        window.push_notification(
            Notification::info(format!("Preparing Essays {}…", update.version()))
                .id::<updates::Update>()
                .autohide(false),
            cx,
        );
        cx.notify();
        let release_url = update.release_url();
        let prepare = self.runtime.spawn(update.prepare());
        cx.spawn_in(window, async move |view, cx| {
            let result = prepare
                .await
                .map_err(|error| error.to_string())
                .and_then(|result| result);
            let _ = view.update_in(cx, |view, window, cx| {
                view.update_task = None;
                window.remove_notification::<updates::Update>(cx);
                let result = result.and_then(|prepared| {
                    if !view.flush(cx) {
                        return Err("Save the open note and try again.".into());
                    }
                    prepared.launch()
                });
                match result {
                    Ok(()) => cx.quit(),
                    Err(error) => window.push_notification(
                        Notification::error(format!("Couldn’t install the update. {error}"))
                            .action(move |_, _, _| {
                                let url = release_url.clone();
                                Button::new("download-update")
                                    .label("Open download page")
                                    .on_click(move |_, _, cx| cx.open_url(&url))
                            }),
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[derive(Clone, Copy)]
enum UpdateTask {
    Checking,
    Preparing,
}

pub(crate) struct UpdateSession {
    pub checked: bool,
}
impl Global for UpdateSession {}

use theme::apply_appearance;

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = self.service.settings();
        let service = self.service.clone();
        div()
            .id("workspace")
            .key_context("Essays")
            .track_focus(&self.workspace_focus)
            .v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .when(cfg!(target_os = "windows"), |root| {
                root.font(theme::ui_font(cx))
            })
            .on_action(cx.listener(|this, _: &NewNote, window, cx| this.new_note(window, cx)))
            .on_action(cx.listener(|this, _: &FindNotes, window, cx| {
                this.search.update(cx, |input, cx| {
                    input.focus(window, cx);
                    input.select_all(window, cx);
                });
            }))
            .on_action(cx.listener(|this, _: &SaveNote, _, cx| {
                this.flush(cx);
            }))
            .on_action(
                cx.listener(|this, _: &LiveView, window, cx| this.set_mode(View::Live, window, cx)),
            )
            .on_action(cx.listener(|this, _: &SourceView, window, cx| {
                this.set_mode(View::Source, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &SplitView, window, cx| {
                    this.set_mode(View::Split, window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &PreviewView, window, cx| {
                this.set_mode(View::Preview, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &OpenSettings, window, cx| this.settings_dialog(window, cx)),
            )
            .on_action(cx.listener(|this, _: &Help, window, cx| this.help_dialog(window, cx)))
            .child(
                div().flex_1().min_h_0().overflow_hidden().child(
                    h_resizable("workspace-panes")
                        .with_state(&self.panels)
                        .on_resize(move |state, _, cx| {
                            if let [sidebar, list, ..] = &state.read(cx).sizes()[..] {
                                let (sidebar, list) = (f32::from(*sidebar), f32::from(*list));
                                if let Err(error) = service.save_settings(|s| {
                                    s.sidebar_width = Some(sidebar);
                                    s.list_width = Some(list);
                                }) {
                                    eprintln!("Couldn’t save pane sizes: {error}");
                                }
                            }
                        })
                        .child(
                            resizable_panel()
                                .size(px(settings.sidebar_width.unwrap_or(218.)))
                                .size_range(px(150.)..px(420.))
                                .child(self.sidebar(settings.sync.enabled, window, cx)),
                        )
                        .child(
                            resizable_panel()
                                .size(px(settings.list_width.unwrap_or(260.)))
                                .size_range(px(180.)..px(500.))
                                .child(self.note_list(cx)),
                        )
                        .child(
                            resizable_panel()
                                .size_range(px(300.)..px(f32::MAX))
                                .child(self.note_editor(&settings, cx)),
                        ),
                ),
            )
            .when_some(self.message.clone(), |root, (error, message)| {
                let color = if error {
                    cx.theme().danger
                } else {
                    cx.theme().muted_foreground
                };
                root.child(
                    div()
                        .h_flex()
                        .justify_between()
                        .px_3()
                        .py_1()
                        .gap_2()
                        .border_t_1()
                        .border_color(cx.theme().border)
                        .text_sm()
                        .text_color(color)
                        .child(message)
                        .child(
                            Button::new("dismiss-message")
                                .ghost()
                                .label("Dismiss")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.message = None;
                                    cx.notify();
                                })),
                        ),
                )
            })
    }
}
