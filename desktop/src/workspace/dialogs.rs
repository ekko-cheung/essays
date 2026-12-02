use super::{panes::note_title, *};
use crate::{
    cloud, desktop,
    image_storage::PROVIDERS,
    settings::{CloseAction, MarkdownTypography, Settings, SettingsInput},
};
use gpui_kit::assets::IconName as WorkspaceIcon;
use gpui_kit::component::{
    Disableable, Icon, IndexPath, Selectable, Sizable, WindowExt,
    checkbox::Checkbox,
    color_picker::{ColorPicker, ColorPickerState},
    dialog::{Confirm, DialogButtonProps},
    form::{Field, Form},
    input::Input,
    notification::Notification,
    select::{SearchableVec, Select, SelectState},
};

#[derive(Clone, Copy)]
pub(super) enum Metadata {
    Status,
    Tag,
}

#[derive(Clone)]
pub(super) struct MetadataItem {
    id: String,
    name: String,
    color: String,
    icon: Option<String>,
    note_count: i64,
}

impl Metadata {
    fn singular(self) -> &'static str {
        match self {
            Self::Status => "status",
            Self::Tag => "tag",
        }
    }
    fn plural(self) -> &'static str {
        match self {
            Self::Status => "Statuses",
            Self::Tag => "Tags",
        }
    }

    fn save(
        self,
        db: &essays_core::Db,
        item: Option<&str>,
        values: NameFormValues<'_>,
        note: Option<&str>,
    ) -> essays_core::Result<()> {
        let NameFormValues { name, color, icon } = values;
        let color = color.unwrap_or(essays_core::tag::DEFAULT_TAG_COLOR);
        match (self, item) {
            (Self::Status, Some(id)) => db.update_status_with_icon(id, name, color, icon),
            (Self::Tag, Some(id)) => db.update_tag(id, name, color),
            (Self::Status, None) => db.create_status_with_icon(name, color, icon).map(drop),
            (Self::Tag, None) => match note {
                Some(note) => db.create_tag_for_note(note, name, color).map(drop),
                None => db.create_tag(name, color).map(drop),
            },
        }
    }
}

impl Workspace {
    pub(super) fn notebook_dialog(
        &mut self,
        parent: Option<String>,
        notebook: Option<Notebook>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let heading = if notebook.is_some() {
            "Edit notebook"
        } else if parent.is_some() {
            "New sub-notebook"
        } else {
            "New notebook"
        };
        let name = notebook.as_ref().map_or("", |n| n.name.as_str());
        let icon = notebook.as_ref().and_then(|n| n.icon.as_deref());
        let owner = cx.entity().downgrade();
        let edit_id = notebook.as_ref().map(|n| n.id.clone());
        open_name_form(
            heading.into(),
            name,
            None,
            Some((WorkspaceIcon::Book, icon)),
            window,
            cx,
            move |values, window, cx| {
                owner
                    .update(cx, |view, cx| {
                        let result = view.service.db(|db| {
                            if let Some(id) = &edit_id {
                                db.update_notebook_with_icon(id, values.name, values.icon)?;
                                Ok(None)
                            } else {
                                db.create_notebook_with_icon(
                                    parent.as_deref(),
                                    values.name,
                                    values.icon,
                                )
                                .map(Some)
                            }
                        })?;
                        if let Some(new) = result {
                            if let Some(parent) = &new.parent_id {
                                view.collapsed.remove(parent);
                            }
                            view.refresh(window, cx);
                            view.select_notebook(Some(new.id), window, cx);
                        } else {
                            view.refresh(window, cx);
                        }
                        Ok(())
                    })
                    .map_err(|e| e.to_string())?
            },
        );
    }

    pub(super) fn delete_notebook(
        &mut self,
        notebook: Notebook,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let owner = cx.entity().downgrade();
        confirm_delete(
            format!("Delete “{}”?", notebook.name),
            "This also deletes its sub-notebooks and their notes.",
            window,
            cx,
            move |window, cx| {
                owner
                    .update(cx, |view, cx| {
                        if !view.flush(cx) {
                            return Err("Save the open note before deleting this notebook.".into());
                        }
                        view.service.db(|db| db.delete_notebook(&notebook.id))?;
                        view.refresh(window, cx);
                        Ok(())
                    })
                    .map_err(|e| e.to_string())?
            },
        );
    }

    pub(super) fn delete_note(
        &mut self,
        note: NoteSummary,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let owner = cx.entity().downgrade();
        confirm_delete(
            format!("Delete “{}”?", note_title(&note.title)),
            "This deletes the note from this device and synced devices.",
            window,
            cx,
            move |window, cx| {
                owner
                    .update(cx, |view, cx| {
                        view.service.db(|db| db.delete_note(&note.id))?;
                        if view.note.as_ref().is_some_and(|open| open.id == note.id) {
                            view.loaded_note(None, window, cx);
                        }
                        view.refresh(window, cx);
                        Ok(())
                    })
                    .map_err(|e| e.to_string())?
            },
        );
    }

    pub(super) fn manage_dialog(
        &mut self,
        kind: Metadata,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let owner = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
            let Some(entity) = owner.upgrade() else {
                return dialog;
            };
            let view = entity.read(cx);
            let items: Vec<_> = match kind {
                Metadata::Status => view
                    .statuses
                    .iter()
                    .map(|s| MetadataItem {
                        id: s.id.clone(),
                        name: s.name.clone(),
                        color: s.color.clone(),
                        icon: s.icon.clone(),
                        note_count: s.note_count,
                    })
                    .collect(),
                Metadata::Tag => view
                    .tags
                    .iter()
                    .map(|t| MetadataItem {
                        id: t.id.clone(),
                        name: t.name.clone(),
                        color: t.color.clone(),
                        icon: None,
                        note_count: t.note_count,
                    })
                    .collect(),
            };
            let create = owner.clone();
            dialog
                .title(kind.plural())
                .child(
                    div()
                        .id("metadata-list")
                        .v_flex()
                        .gap_1()
                        .max_h_64()
                        .overflow_y_scroll()
                        .when(items.is_empty(), |list| {
                            list.child(
                                div()
                                    .p_2()
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(format!("No {} yet", kind.plural().to_lowercase())),
                            )
                        })
                        .children(items.into_iter().map(|item| {
                            let edit = owner.clone();
                            let delete = owner.clone();
                            let removal = (item.id.clone(), item.name.clone());
                            let key: SharedString = item.id.clone().into();
                            let marker = match kind {
                                Metadata::Status => {
                                    Icon::new(icons::status_icon(&item.id, item.icon.as_deref()))
                                        .small()
                                        .text_color(
                                            theme::status_color(&item.color, cx)
                                                .unwrap_or(cx.theme().muted_foreground),
                                        )
                                        .into_any_element()
                                }
                                Metadata::Tag => div()
                                    .size_2()
                                    .rounded_full()
                                    .when_some(color_strip(&item.color), |dot, color| dot.bg(color))
                                    .into_any_element(),
                            };
                            div()
                                .h_flex()
                                .gap_2()
                                .px_2()
                                .py_1()
                                .child(marker)
                                .child(div().flex_1().truncate().child(item.name.clone()))
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(item.note_count.to_string()),
                                )
                                .child(
                                    Button::new(format!("edit-meta-{key}"))
                                        .ghost()
                                        .small()
                                        .label("Edit…")
                                        .on_click(move |_, window, cx| {
                                            let _ = edit.update(cx, |view, cx| {
                                                view.metadata_dialog(
                                                    kind,
                                                    Some(item.clone()),
                                                    None,
                                                    window,
                                                    cx,
                                                )
                                            });
                                        }),
                                )
                                .child(
                                    Button::new(format!("delete-meta-{key}"))
                                        .ghost()
                                        .small()
                                        .label("Delete…")
                                        .on_click(move |_, window, cx| {
                                            let _ = delete.update(cx, |view, cx| {
                                                view.delete_metadata(
                                                    kind,
                                                    removal.clone(),
                                                    window,
                                                    cx,
                                                )
                                            });
                                        }),
                                )
                        })),
                )
                .footer(
                    Button::new("new-meta")
                        .label(format!("New {}…", kind.singular()))
                        .on_click(move |_, window, cx| {
                            let _ = create.update(cx, |view, cx| {
                                view.metadata_dialog(kind, None, None, window, cx)
                            });
                        }),
                )
        });
    }

    pub(super) fn metadata_dialog(
        &mut self,
        kind: Metadata,
        item: Option<MetadataItem>,
        note: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let heading = format!(
            "{} {}",
            if item.is_some() { "Edit" } else { "New" },
            kind.singular()
        );
        let name = item.as_ref().map_or("", |item| item.name.as_str());
        let color = item
            .as_ref()
            .map_or(essays_core::tag::DEFAULT_TAG_COLOR, |item| {
                item.color.as_str()
            });
        let icon = matches!(kind, Metadata::Status).then(|| {
            let id = item.as_ref().map_or("", |item| item.id.as_str());
            (
                icons::default_status_icon(id),
                item.as_ref().and_then(|item| item.icon.as_deref()),
            )
        });
        let owner = cx.entity().downgrade();
        let edit_id = item.as_ref().map(|item| item.id.clone());
        open_name_form(
            heading,
            name,
            Some((kind, color)),
            icon,
            window,
            cx,
            move |values, window, cx| {
                owner
                    .update(cx, |view, cx| {
                        view.service
                            .db(|db| kind.save(db, edit_id.as_deref(), values, note.as_deref()))?;
                        view.refresh(window, cx);
                        Ok(())
                    })
                    .map_err(|e| e.to_string())?
            },
        );
    }

    fn delete_metadata(
        &mut self,
        kind: Metadata,
        (id, name): (String, String),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let owner = cx.entity().downgrade();
        confirm_delete(
            format!("Delete “{name}”?"),
            "This removes it from every note that uses it.",
            window,
            cx,
            move |window, cx| {
                owner
                    .update(cx, |view, cx| {
                        view.service.db(|db| match kind {
                            Metadata::Status => db.delete_status(&id),
                            Metadata::Tag => db.delete_tag(&id),
                        })?;
                        view.refresh(window, cx);
                        Ok(())
                    })
                    .map_err(|e| e.to_string())?
            },
        );
    }

    pub(super) fn settings_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        let owner = cx.entity().downgrade();
        let form = cx.new(|cx| {
            SettingsForm::new(
                owner,
                self.service.clone(),
                self.runtime.clone(),
                window,
                cx,
            )
        });
        window.open_dialog(cx, move |dialog, _, _| {
            dialog.title("Settings").width(px(535.)).child(form.clone())
        });
    }

    pub(super) fn help_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        let modifier = if cfg!(target_os = "macos") {
            "⌘"
        } else {
            "Ctrl"
        };
        window.open_dialog(cx, move |dialog, _, cx| {
            dialog.title("Keyboard shortcuts").child(
                div().v_flex().gap_2().children(
                    [
                        ("N", "New note"),
                        ("F", "Search notes"),
                        ("S", "Save now"),
                        ("1", "Live preview"),
                        ("2", "Source view"),
                        ("3", "Split view"),
                        ("4", "Preview"),
                        (",", "Settings"),
                        ("/", "Keyboard shortcuts"),
                        ("Q", "Quit Essays"),
                    ]
                    .map(|(key, label)| {
                        div().h_flex().justify_between().gap_4().child(label).child(
                            div()
                                .text_color(cx.theme().muted_foreground)
                                .child(format!("{modifier}+{key}")),
                        )
                    }),
                ),
            )
        });
    }

    pub(super) fn update_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(update) = self.update.clone() else {
            return;
        };
        let owner = cx.entity().downgrade();
        let service = self.service.clone();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let owner = owner.clone();
            let service = service.clone();
            let update = update.clone();
            let version = update.version();
            let version_string = version.to_string();
            let url = update.release_url();
            let (description, action) = if update.can_install() {
                (
                    "Essays will download the update, save your open note, and restart.",
                    "Install and restart",
                )
            } else {
                (
                    "Download the installer for your system from GitHub Releases.",
                    "Open download page",
                )
            };
            dialog
                .title(format!("Essays {version} is available"))
                .description(description)
                .button_props(
                    DialogButtonProps::default()
                        .ok_text(action)
                        .cancel_text("Later"),
                )
                .on_ok(move |_, window, cx| {
                    if update.can_install() {
                        let _ = owner.update(cx, |view, cx| {
                            view.install_update(update.clone(), window, cx)
                        });
                    } else {
                        cx.open_url(&url);
                    }
                    true
                })
                .on_cancel(move |_, window, cx| {
                    if let Err(error) = service
                        .save_settings(|s| s.dismissed_version = Some(version_string.clone()))
                    {
                        window.push_notification(Notification::error(error), cx);
                    }
                    true
                })
        });
    }
}

#[derive(Clone)]
enum ColorField {
    Status(Entity<InputState>),
    Tag(Entity<ColorPickerState>),
}

impl ColorField {
    fn value(&self, cx: &App) -> Option<String> {
        match self {
            Self::Status(state) => Some(state.read(cx).value().to_string()),
            Self::Tag(state) => state.read(cx).value().map(|color| {
                // Tags store opaque RGB. Round the channels to preserve saved colors.
                let Rgba { r, g, b, .. } = color.into();
                let [r, g, b] = [r, g, b].map(|channel| (channel * 255.).round() as u8);
                format!("#{r:02x}{g:02x}{b:02x}")
            }),
        }
    }
}

struct NameFormValues<'a> {
    name: &'a str,
    color: Option<&'a str>,
    icon: Option<&'a str>,
}

fn open_name_form(
    heading: String,
    name: &str,
    color: Option<(Metadata, &str)>,
    icon: Option<(WorkspaceIcon, Option<&str>)>,
    window: &mut Window,
    cx: &mut App,
    submit: impl Fn(NameFormValues<'_>, &mut Window, &mut App) -> Result<()> + 'static,
) {
    let name = cx.new(|cx| InputState::new(window, cx).default_value(name));
    let color = color.map(|(kind, value)| match kind {
        Metadata::Status => {
            ColorField::Status(cx.new(|cx| InputState::new(window, cx).default_value(value)))
        }
        Metadata::Tag => {
            let value = theme::metadata_color(value)
                .or_else(|| theme::metadata_color(essays_core::tag::DEFAULT_TAG_COLOR))
                .expect("valid default tag color");
            ColorField::Tag(cx.new(|cx| ColorPickerState::new(window, cx).default_value(value)))
        }
    });
    let icon = icon.map(|(fallback, current)| icons::picker(fallback, current, window, cx));
    let submit = std::rc::Rc::new(submit);
    let focus = name.clone();
    let save_focus = cx.focus_handle().tab_stop(true);
    window.open_dialog(cx, move |dialog, _, _| {
        let name_state = name.clone();
        let color_state = color.clone();
        let icon_state = icon.clone();
        let submit = submit.clone();
        let save_action = save_focus.clone();
        let form = Form::new().child(Field::new().label("Name").child(Input::new(&name)));
        let form = match &color {
            Some(ColorField::Status(state)) => {
                form.child(Field::new().label("Color").child(Input::new(state)))
            }
            Some(ColorField::Tag(state)) => form.child(
                Field::new()
                    .label("Color")
                    .child(ColorPicker::new(state).accessibility_label("Tag color")),
            ),
            None => form,
        };
        let form = form.when_some(icon.as_ref(), |form, state| {
            form.child(
                Field::new()
                    .label("Icon")
                    .child(Select::new(state).accessibility_label("Icon")),
            )
        });
        dialog
            .title(heading.clone())
            .overlay_closable(false)
            .on_ok(move |_, window, cx| {
                let name = name_state.read(cx).value();
                let color = color_state.as_ref().and_then(|field| field.value(cx));
                let icon = icon_state
                    .as_ref()
                    .and_then(|state| state.read(cx).selected_value().cloned().flatten());
                let values = NameFormValues {
                    name: &name,
                    color: color.as_deref(),
                    icon: icon.as_deref(),
                };
                match submit(values, window, cx) {
                    Ok(()) => true,
                    Err(error) => {
                        window.push_notification(Notification::error(error), cx);
                        false
                    }
                }
            })
            .child(form)
            .footer(
                div()
                    .h_flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("cancel")
                            .label("Cancel")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("save")
                            .primary()
                            .label("Save")
                            .track_focus(&save_focus)
                            .on_click(move |_, window, cx| {
                                save_action.dispatch_action(
                                    &Confirm { secondary: false },
                                    window,
                                    cx,
                                );
                            }),
                    ),
            )
    });
    focus.update(cx, |input, cx| {
        input.focus(window, cx);
        input.select_all(window, cx);
    });
}

fn confirm_delete(
    title: String,
    description: &'static str,
    window: &mut Window,
    cx: &mut App,
    delete: impl Fn(&mut Window, &mut App) -> Result<()> + 'static,
) {
    let delete = std::rc::Rc::new(delete);
    window.open_alert_dialog(cx, move |dialog, _, _| {
        let delete = delete.clone();
        dialog
            .confirm()
            .title(title.clone())
            .description(description)
            .button_props(
                DialogButtonProps::default()
                    .ok_text("Delete")
                    .cancel_text("Cancel")
                    .ok_variant(gpui_kit::component::button::ButtonVariant::Danger),
            )
            .on_ok(move |_, window, cx| match delete(window, cx) {
                Ok(()) => true,
                Err(error) => {
                    window.push_notification(Notification::error(error), cx);
                    false
                }
            })
    });
}

fn color_strip(color: &str) -> Option<Rgba> {
    u32::from_str_radix(color.strip_prefix('#')?, 16)
        .ok()
        .map(rgb)
}

struct SettingsForm {
    owner: WeakEntity<Workspace>,
    _workspace_subscription: Option<Subscription>,
    service: Arc<Service>,
    runtime: Handle,
    draft: Settings,
    markdown_font: Entity<SelectState<SearchableVec<String>>>,
    markdown_size: Entity<SelectState<SearchableVec<String>>>,
    image_fields: Vec<Vec<Entity<InputState>>>,
    image_provider: usize,
    account: Entity<InputState>,
    database: Entity<InputState>,
    token: Entity<InputState>,
    interval: Entity<InputState>,
    testing: bool,
    test_status: Option<(bool, SharedString)>,
}

impl SettingsForm {
    fn new(
        owner: WeakEntity<Workspace>,
        service: Arc<Service>,
        runtime: Handle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let draft = service.settings();
        let mut fonts = cx.text_system().all_font_names();
        if let Some(saved) = &draft.markdown.font_family {
            fonts.push(saved.clone());
        }
        fonts.sort_unstable();
        fonts.dedup();
        let selected_font = draft
            .markdown
            .font_family
            .as_ref()
            .and_then(|font| fonts.binary_search(font).ok())
            .map(|index| IndexPath::default().row(index));
        let markdown_font = cx.new(|cx| {
            SelectState::new(SearchableVec::from(fonts), selected_font, window, cx).searchable(true)
        });
        let font_sizes: Vec<_> = MarkdownTypography::FONT_SIZES
            .map(|size| size.to_string())
            .collect();
        let selected_size = IndexPath::new(usize::from(
            draft.markdown.font_size() - MarkdownTypography::FONT_SIZES.start(),
        ));
        let markdown_size = cx.new(|cx| {
            SelectState::new(
                SearchableVec::from(font_sizes),
                Some(selected_size),
                window,
                cx,
            )
        });
        let image_provider = PROVIDERS
            .iter()
            .position(|provider| provider.id == draft.image_storage.provider)
            .unwrap_or_default();
        let image_fields = PROVIDERS
            .iter()
            .map(|provider| {
                let options = draft.image_storage.options.get(provider.id);
                provider
                    .fields
                    .iter()
                    .map(|field| {
                        let value = options
                            .and_then(|options| options.get(field.key))
                            .map_or("", String::as_str);
                        cx.new(|cx| {
                            InputState::new(window, cx)
                                .masked(field.secret)
                                .default_value(value)
                                .placeholder(field.placeholder)
                        })
                    })
                    .collect()
            })
            .collect();
        let account =
            cx.new(|cx| InputState::new(window, cx).default_value(draft.sync.account_id.clone()));
        let database =
            cx.new(|cx| InputState::new(window, cx).default_value(draft.sync.database_id.clone()));
        let token = cx.new(|cx| {
            InputState::new(window, cx).masked(true).placeholder(
                if draft.sync.api_token.is_empty() {
                    "API token"
                } else {
                    "Token saved"
                },
            )
        });
        let interval = cx.new(|cx| {
            InputState::new(window, cx).default_value(draft.sync.interval_minutes.to_string())
        });
        let workspace_subscription = owner
            .upgrade()
            .map(|workspace| cx.observe(&workspace, |_, _, cx| cx.notify()));
        Self {
            owner,
            _workspace_subscription: workspace_subscription,
            service,
            runtime,
            draft,
            markdown_font,
            markdown_size,
            image_fields,
            image_provider,
            account,
            database,
            token,
            interval,
            testing: false,
            test_status: None,
        }
    }

    fn fields(&self, cx: &App) -> Result<SettingsInput> {
        let interval = self
            .interval
            .read(cx)
            .value()
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|n| (1..=1440).contains(n))
            .ok_or("Enter a sync interval from 1 to 1440 minutes.")?;
        let token = self.token.read(cx).value();
        Ok(SettingsInput {
            close_action: self.draft.close_action,
            auto_close_brackets: self.draft.auto_close_brackets,
            sync_enabled: self.draft.sync.enabled,
            account_id: self.account.read(cx).value().to_string(),
            database_id: self.database.read(cx).value().to_string(),
            api_token: (!token.trim().is_empty()).then(|| token.to_string()),
            auto_sync: self.draft.sync.auto_sync,
            interval_minutes: interval,
        })
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let provider = &PROVIDERS[self.image_provider];
        let options = provider
            .fields
            .iter()
            .zip(&self.image_fields[self.image_provider])
            .filter_map(|(field, input)| {
                let value = input.read(cx).value();
                let value = value.trim();
                (!value.is_empty()).then(|| (field.key.to_owned(), value.to_owned()))
            })
            .collect();
        let mut image_storage = self.draft.image_storage.clone();
        if let Err(error) = image_storage.configure(provider, options, self.service.profile_dir()) {
            window.push_notification(Notification::error(error), cx);
            return false;
        }
        let result = self.fields(cx).and_then(|fields| {
            let font_size = self
                .markdown_size
                .read(cx)
                .selected_value()
                .and_then(|size| size.parse().ok())
                .unwrap_or_else(|| self.draft.markdown.font_size());
            let font_family = self.markdown_font.read(cx).selected_value().cloned();
            self.service.save_settings(|s| {
                s.apply(fields);
                s.appearance = self.draft.appearance;
                s.markdown = MarkdownTypography {
                    font_family,
                    font_size,
                };
                s.auto_check_updates = self.draft.auto_check_updates;
                s.image_storage = image_storage;
            })
        });
        if let Err(error) = result {
            self.test_status = Some((true, error.into()));
            cx.notify();
            return false;
        }
        let settings = self.service.settings();
        apply_appearance(settings.appearance, window, cx);
        if let Err(error) = desktop::refresh_tray(cx) {
            window.push_notification(Notification::error(error), cx);
        }
        let _ = self.owner.update(cx, |view, cx| {
            view.editor.update(cx, |editor, cx| {
                editor.set_auto_close(settings.auto_close_brackets, window, cx)
            });
            view.live_editor.update(cx, |_, cx| cx.notify());
            cx.notify();
        });
        true
    }

    fn image_storage_fields(&self, cx: &Context<Self>) -> impl IntoElement {
        let selected = self.image_provider;
        let fields = PROVIDERS[selected]
            .fields
            .iter()
            .zip(&self.image_fields[selected]);
        let help = (PROVIDERS[selected].help)(self.service.profile_dir());
        div()
            .v_flex()
            .gap_2()
            .border_t_1()
            .border_color(cx.theme().border)
            .pt_3()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Image storage"),
            )
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .gap_1()
                    .children(PROVIDERS.iter().enumerate().map(|(index, provider)| {
                        Button::new(provider.id)
                            .outline()
                            .small()
                            .label(provider.label)
                            .selected(selected == index)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.image_provider = index;
                                cx.notify();
                            }))
                    })),
            )
            .child(fields.fold(Form::new(), |form, (field, input)| {
                form.child(Field::new().label(field.label).child(Input::new(input)))
            }))
            .when_some(help, |section, help| {
                section.child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(help),
                )
            })
    }

    fn test_connection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.testing {
            return;
        }
        let fields = match self.fields(cx) {
            Ok(fields) => fields,
            Err(error) => {
                self.test_status = Some((true, error.into()));
                cx.notify();
                return;
            }
        };
        let mut settings = self.service.settings();
        settings.apply(fields);
        self.testing = true;
        self.test_status = Some((false, "Testing connection…".into()));
        cx.notify();
        let task = self
            .runtime
            .spawn(async move { cloud::test_connection(&settings.sync).await });
        cx.spawn_in(window, async move |form, cx| {
            let result = task
                .await
                .map_err(|e| e.to_string())
                .and_then(|result| result);
            let _ = form.update_in(cx, |form, _, cx| {
                form.testing = false;
                form.test_status = Some(match result {
                    Ok(()) => (false, "Connected to Cloudflare D1.".into()),
                    Err(error) => (true, format!("Couldn’t connect. {error}").into()),
                });
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for SettingsForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let appearance = self.draft.appearance;
        let close = self.draft.close_action;
        let sync_active = self.draft.sync.enabled;
        let (update_task, syncing) = self.owner.upgrade().map_or((None, false), |view| {
            let view = view.read(cx);
            (view.update_task, view.syncing)
        });
        let sync_status = self.service.sync_status().map_or_else(
            |error| format!("Couldn’t read sync status. {error}"),
            |(pending, last)| {
                let last = last.map_or("Never synced".into(), |time| {
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_millis() as i64;
                    let minutes = (now.saturating_sub(time) / 60_000).max(0);
                    if minutes == 0 {
                        "Synced just now".into()
                    } else {
                        format!("Synced {minutes} min ago")
                    }
                });
                format!("{last} · {pending} pending")
            },
        );
        let max_height = (window.viewport_size().height - px(200.)).max(px(180.));
        div()
            .v_flex()
            .gap_3()
            .child(
                div()
                    .id("settings-scroll")
                    .v_flex()
                    .gap_4()
                    .max_h(max_height)
                    .overflow_y_scroll()
                    .pr_2()
                    .child(
                        div()
                            .v_flex()
                            .gap_2()
                            .child(div().font_weight(FontWeight::SEMIBOLD).child("Appearance"))
                            .child(
                                div().h_flex().gap_1().children(
                                    [
                                        ("System", Appearance::System),
                                        ("Light", Appearance::Light),
                                        ("Dark", Appearance::Dark),
                                    ]
                                    .map(|(label, mode)| {
                                        Button::new(label)
                                            .outline()
                                            .small()
                                            .label(label)
                                            .selected(appearance == mode)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.draft.appearance = mode;
                                                cx.notify();
                                            }))
                                    }),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .v_flex()
                            .gap_2()
                            .border_t_1()
                            .border_color(cx.theme().border)
                            .pt_3()
                            .child(div().font_weight(FontWeight::SEMIBOLD).child("Markdown"))
                            .child(
                                Form::new()
                                    .child(
                                        Field::new().label("Font").child(
                                            Select::new(&self.markdown_font)
                                                .w_full()
                                                .placeholder("Default")
                                                .accessibility_label("Markdown font")
                                                .search_placeholder("Search installed fonts")
                                                .cleanable(true),
                                        ),
                                    )
                                    .child(
                                        Field::new().label("Font size (px)").child(
                                            Select::new(&self.markdown_size)
                                                .w(px(96.))
                                                .accessibility_label("Markdown font size"),
                                        ),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .v_flex()
                            .gap_2()
                            .border_t_1()
                            .border_color(cx.theme().border)
                            .pt_3()
                            .child(div().font_weight(FontWeight::SEMIBOLD).child("General"))
                            .child(
                                Checkbox::new("auto-close")
                                    .label("Complete brackets and code fences")
                                    .checked(self.draft.auto_close_brackets)
                                    .on_change(cx.listener(|this, value: &bool, _, cx| {
                                        this.draft.auto_close_brackets = *value;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Checkbox::new("close-to-tray")
                                    .label("Keep running in the tray when the window closes")
                                    .checked(close == CloseAction::MinimizeToTray)
                                    .on_change(cx.listener(|this, value: &bool, _, cx| {
                                        this.draft.close_action = if *value {
                                            CloseAction::MinimizeToTray
                                        } else {
                                            CloseAction::Quit
                                        };
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(self.image_storage_fields(cx))
                    .child(
                        div()
                            .v_flex()
                            .gap_2()
                            .border_t_1()
                            .border_color(cx.theme().border)
                            .pt_3()
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("Cloudflare D1 sync"),
                            )
                            .child(
                                Checkbox::new("enable-sync")
                                    .label("Enable sync")
                                    .checked(sync_active)
                                    .on_change(cx.listener(|this, value: &bool, _, cx| {
                                        this.draft.sync.enabled = *value;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Form::new()
                                    .child(
                                        Field::new()
                                            .label("Account ID")
                                            .child(Input::new(&self.account)),
                                    )
                                    .child(
                                        Field::new()
                                            .label("Database ID")
                                            .child(Input::new(&self.database)),
                                    )
                                    .child(
                                        Field::new()
                                            .label("API token")
                                            .child(Input::new(&self.token)),
                                    )
                                    .child(
                                        Field::new()
                                            .label("Interval in minutes")
                                            .child(Input::new(&self.interval)),
                                    ),
                            )
                            .child(
                                Checkbox::new("auto-sync")
                                    .label("Sync automatically")
                                    .checked(self.draft.sync.auto_sync)
                                    .on_change(cx.listener(|this, value: &bool, _, cx| {
                                        this.draft.sync.auto_sync = *value;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(sync_status),
                            )
                            .child(
                                div()
                                    .h_flex()
                                    .gap_2()
                                    .child(
                                        Button::new("test-sync")
                                            .outline()
                                            .small()
                                            .label("Test connection")
                                            .disabled(self.testing)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.test_connection(window, cx)
                                            })),
                                    )
                                    .child(
                                        Button::new("save-sync")
                                            .outline()
                                            .small()
                                            .label("Save and sync")
                                            .disabled(!sync_active || syncing)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                if this.save(window, cx) {
                                                    window.close_dialog(cx);
                                                    let _ = this
                                                        .owner
                                                        .update(cx, |view, cx| view.sync_now(cx));
                                                }
                                            })),
                                    ),
                            )
                            .when_some(self.test_status.clone(), |section, (error, status)| {
                                section.child(
                                    div()
                                        .text_sm()
                                        .text_color(if error {
                                            cx.theme().danger
                                        } else {
                                            cx.theme().muted_foreground
                                        })
                                        .child(status),
                                )
                            }),
                    )
                    .child(
                        div()
                            .v_flex()
                            .gap_2()
                            .border_t_1()
                            .border_color(cx.theme().border)
                            .pt_3()
                            .child(
                                div()
                                    .h_flex()
                                    .justify_between()
                                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Updates"))
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(concat!("Essays ", env!("CARGO_PKG_VERSION"))),
                                    ),
                            )
                            .child(
                                Checkbox::new("auto-updates")
                                    .label("Check for updates at startup")
                                    .checked(self.draft.auto_check_updates)
                                    .on_change(cx.listener(|this, value: &bool, _, cx| {
                                        this.draft.auto_check_updates = *value;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("check-update")
                                    .outline()
                                    .small()
                                    .label(match update_task {
                                        Some(UpdateTask::Checking) => "Checking for updates…",
                                        Some(UpdateTask::Preparing) => "Preparing update…",
                                        None => "Check for updates",
                                    })
                                    .disabled(update_task.is_some())
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        let _ = this.owner.update(cx, |view, cx| {
                                            view.check_updates(true, window, cx)
                                        });
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .h_flex()
                    .justify_end()
                    .gap_2()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .pt_3()
                    .child(
                        Button::new("cancel-settings")
                            .label("Cancel")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("save-settings")
                            .primary()
                            .label("Save")
                            .on_click(cx.listener(|this, _, window, cx| {
                                if this.save(window, cx) {
                                    window.close_dialog(cx);
                                }
                            })),
                    ),
            )
    }
}
