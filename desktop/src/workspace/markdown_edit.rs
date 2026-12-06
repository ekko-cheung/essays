use super::{View, Workspace};
use gpui_kit::{
    App, ClipboardEntry, ClipboardItem, Context, Entity, EntityInputHandler, Focusable, Image,
    ImageFormat, KeyDownEvent, Window,
    base::input::{
        AutoClosingPair, BracketPair, InputBaseState, MultiLineMode,
        language_config::LanguageConfig, set_language_config,
    },
    component::{WindowExt, button::Button, notification::Notification},
};
use markdown::mdast::Node;
use std::path::{Path, PathBuf};

enum PastedImage {
    Encoded(Image),
    File(PathBuf, ImageFormat),
}

impl PastedImage {
    async fn read(self) -> crate::service::Result<Image> {
        match self {
            Self::Encoded(image) => Ok(image),
            Self::File(path, format) => tokio::task::spawn_blocking(move || {
                std::fs::read(&path)
                    .map(|bytes| Image::from_bytes(format, bytes))
                    .map_err(|error| format!("Couldn’t read {}. {error}", path.display()))
            })
            .await
            .map_err(|error| error.to_string())?,
        }
    }
}

fn clipboard_images(clipboard: ClipboardItem) -> Vec<PastedImage> {
    let mut images = Vec::new();
    let mut files = Vec::new();
    for entry in clipboard.into_entries() {
        match entry {
            ClipboardEntry::Image(image) => images.push(PastedImage::Encoded(image)),
            ClipboardEntry::ExternalPaths(paths) => files.extend(paths.0),
            ClipboardEntry::String(_) => {}
        }
    }
    if !images.is_empty() {
        return images;
    }

    // Let the editor paste paths as text if any of the copied files is not an image.
    files
        .into_iter()
        .map(|path| image_file_format(&path).map(|format| PastedImage::File(path, format)))
        .collect::<Option<Vec<_>>>()
        .unwrap_or_default()
}

fn image_file_format(path: &Path) -> Option<ImageFormat> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => Some(ImageFormat::Png),
        "jpg" | "jpeg" => Some(ImageFormat::Jpeg),
        "webp" => Some(ImageFormat::Webp),
        "gif" => Some(ImageFormat::Gif),
        "svg" => Some(ImageFormat::Svg),
        "bmp" => Some(ImageFormat::Bmp),
        "tif" | "tiff" => Some(ImageFormat::Tiff),
        "ico" => Some(ImageFormat::Ico),
        "pnm" | "pbm" | "pgm" | "ppm" => Some(ImageFormat::Pnm),
        _ => None,
    }
}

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
        let images = clipboard_images(clipboard);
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
                let image = match image.read().await {
                    Ok(image) => image,
                    Err(error) => return (links.join("\n"), Some(error)),
                };
                match settings.image_storage.save(&data, image).await {
                    Ok(reference) => links.push(format!("![Image](<{reference}>)")),
                    Err(error) => return (links.join("\n"), Some(error)),
                }
            }
            (links.join("\n"), None)
        });
        cx.spawn_in(window, async move |view, cx| {
            let (mut markdown, error) = match save.await {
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
                    if live {
                        // Move the caret past the image range so its preview appears immediately.
                        markdown.push('\n');
                    }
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
    use super::{clipboard_images, starts_fence};
    use crate::image_storage::ImageStorageSettings;
    use gpui_kit::{ClipboardEntry, ClipboardItem, ExternalPaths, ImageFormat};
    use std::path::PathBuf;

    #[tokio::test]
    async fn copied_image_files_are_saved_as_managed_attachments() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("示例 image.PNG");
        let bytes = include_bytes!("../../assets/32x32.png");
        std::fs::write(&path, bytes).unwrap();
        let clipboard = ClipboardItem {
            entries: vec![ClipboardEntry::ExternalPaths(ExternalPaths(
                [path].into_iter().collect(),
            ))],
        };
        let mut images = clipboard_images(clipboard);
        assert_eq!(images.len(), 1);
        let image = images.pop().unwrap().read().await.unwrap();
        assert_eq!(image.format, ImageFormat::Png);

        let reference = ImageStorageSettings::default()
            .save(directory.path(), image)
            .await
            .unwrap();
        assert!(reference.starts_with("pic/"));
        assert_eq!(
            std::fs::read(directory.path().join(reference)).unwrap(),
            bytes
        );
    }

    #[test]
    fn plain_path_text_and_mixed_file_lists_use_the_normal_paste() {
        assert!(clipboard_images(ClipboardItem::new_string("image.png".into())).is_empty());
        let clipboard = ClipboardItem {
            entries: vec![ClipboardEntry::ExternalPaths(ExternalPaths(
                ["image.png", "notes.txt"]
                    .into_iter()
                    .map(PathBuf::from)
                    .collect(),
            ))],
        };
        assert!(clipboard_images(clipboard).is_empty());
    }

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
