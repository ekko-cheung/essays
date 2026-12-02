use super::{View, Workspace};
use gpui_kit::{
    App, ClipboardEntry, ClipboardItem, Context, Entity, EntityInputHandler, Focusable,
    KeyDownEvent, Window,
    base::input::{
        AutoClosingPair, BracketPair, InputBaseState, MultiLineMode,
        language_config::LanguageConfig, set_language_config,
    },
    component::{WindowExt, button::Button, notification::Notification},
};
use markdown::mdast::Node;

impl Workspace {
    pub(super) fn paste_image<M: MultiLineMode>(
        &mut self,
        editor: Entity<InputBaseState<M>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(note_id) = self.note.as_ref().map(|note| note.id.clone()) else {
            return;
        };
        if !editor.read(cx).is_editable() {
            return;
        }
        let Some(clipboard) = cx.read_from_clipboard() else {
            return;
        };
        let images: Vec<_> = clipboard
            .into_entries()
            .filter_map(|entry| match entry {
                ClipboardEntry::Image(image) => Some(image),
                _ => None,
            })
            .collect();
        if images.is_empty() {
            return;
        }
        cx.stop_propagation();
        self.image_saves += 1;
        cx.notify();

        let state = editor.read(cx);
        let text = state.text().clone();
        let selection = state.selected_range();
        let settings = self.service.settings();
        let live = settings.view == View::Live;
        let data = self.service.profile_dir().to_owned();
        let save = self.runtime.spawn(async move {
            let mut links = Vec::new();
            for image in images {
                match settings.image_storage.save(&data, image).await {
                    Ok(reference) => links.push(format!("![Image](<{reference}>)")),
                    Err(error) => return (links.join("\n"), Some(error)),
                }
            }
            (links.join("\n"), None)
        });
        cx.spawn_in(window, async move |view, cx| {
            let (markdown, error) = match save.await {
                Ok(result) => result,
                Err(error) => (String::new(), Some(error.to_string())),
            };
            let _ = view.update_in(cx, |view, window, cx| {
                view.image_saves -= 1;
                cx.notify();
                if let Some(error) = error {
                    view.report(error, cx);
                }
                if markdown.is_empty() {
                    return;
                }
                let mode = view.service.settings().view;
                let state = editor.read(cx);
                if view.note.as_ref().is_some_and(|note| note.id == note_id)
                    && mode != View::Preview
                    && (mode == View::Live) == live
                    && state.focus_handle(cx).is_focused(window)
                    && state.text() == &text
                    && state.selected_range() == selection
                {
                    editor.update(cx, |state, cx| state.replace(markdown, window, cx));
                } else {
                    window.push_notification(
                        Notification::info("Image saved. The paste location has changed.").action(
                            move |_, _, _| {
                                let markdown = markdown.clone();
                                Button::new("copy-image-link")
                                    .label("Copy Markdown")
                                    .on_click(move |_, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            markdown.clone(),
                                        ));
                                    })
                            },
                        ),
                        cx,
                    );
                }
            });
        })
        .detach();
    }
}

pub(super) fn register_brackets(cx: &mut App) {
    // Use the Markdown syntax provider with prose-friendly pairing rules.
    let pairs = [("(", ")"), ("[", "]"), ("{", "}")];
    let rules = LanguageConfig::default()
        .brackets(pairs.map(|(open, close)| BracketPair::new(open, close)))
        .auto_closing_pairs(pairs.map(|(open, close)| AutoClosingPair::new(open, close)));
    set_language_config("markdown", rules, cx);
}

pub(super) fn complete_fence<M: MultiLineMode>(
    editor: &Entity<InputBaseState<M>>,
    event: &KeyDownEvent,
    window: &mut Window,
    cx: &mut App,
) {
    if event.keystroke.key_char.as_deref() != Some("`") {
        return;
    }
    let completed = editor.update(cx, |state, cx: &mut Context<InputBaseState<M>>| {
        if !state.selected_range().is_empty() || state.marked_text_range(window, cx).is_some() {
            return false;
        }
        let cursor = state.cursor();
        let text = state.text();
        if cursor < 2
            || !text.is_char_boundary(cursor - 2)
            || text.slice(cursor - 2..cursor) != "``"
        {
            return false;
        }
        if !starts_fence(&state.value(), cursor) {
            return false;
        }
        state.insert("`\n```", window, cx);
        state.set_selected_range(cursor + 1..cursor + 1, cx);
        true
    });
    if completed {
        cx.stop_propagation();
        window.prevent_default();
    }
}

fn starts_fence(text: &str, cursor: usize) -> bool {
    let (before, after) = text.split_at(cursor);
    let line = before.rsplit('\n').next().unwrap_or_default();
    let indent = line.len().saturating_sub(2);
    if indent > 3
        || !line
            .strip_suffix("``")
            .is_some_and(|prefix| prefix.bytes().all(|byte| byte == b' '))
        || !after
            .split('\n')
            .next()
            .unwrap_or_default()
            .trim()
            .is_empty()
    {
        return false;
    }
    let line_start = cursor - line.len();
    markdown::to_mdast(text, &markdown::ParseOptions::gfm())
        .is_ok_and(|document| !inside_code(&document, line_start))
}

fn inside_code(node: &Node, offset: usize) -> bool {
    if !node
        .position()
        .is_some_and(|position| position.start.offset <= offset && offset <= position.end.offset)
    {
        return false;
    }
    matches!(node, Node::Code(_))
        || node
            .children()
            .is_some_and(|children| children.iter().any(|child| inside_code(child, offset)))
}

#[cfg(test)]
mod tests {
    use super::starts_fence;

    #[test]
    fn completes_a_new_fence_without_reopening_existing_code() {
        for text in ["``", "Note\n\n   ``"] {
            assert!(starts_fence(text, text.len()));
        }
        for text in ["text ``", "    ``", "```rust\nabc\n``", "~~~\nabc\n``"] {
            assert!(!starts_fence(text, text.len()));
        }
        assert!(!starts_fence("`` text", 2));
    }
}
