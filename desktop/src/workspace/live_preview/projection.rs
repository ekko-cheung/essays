use super::Replacement;
use gpui_kit::{
    Context, SharedString, Task,
    base::input::{InlineToken, InputContent},
    component::input::TextareaState,
};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

pub(super) struct PendingProjection {
    cancelled: Arc<AtomicBool>,
    result: Arc<Mutex<Option<InputContent>>>,
    _task: Task<()>,
}

impl PendingProjection {
    pub(super) fn spawn(
        source: SharedString,
        markers: &[&Replacement],
        cx: &mut Context<TextareaState>,
    ) -> Self {
        let markers = markers
            .iter()
            .map(|marker| (**marker).clone())
            .collect::<Vec<_>>();
        let cancelled = Arc::new(AtomicBool::new(false));
        let result = Arc::new(Mutex::new(None));
        let work = cx.background_executor().spawn({
            let cancelled = cancelled.clone();
            async move { build(source, markers.iter(), &cancelled) }
        });
        let task = cx.spawn({
            let result = result.clone();
            async move |editor, cx| {
                if let Some(content) = work.await {
                    *result.lock().unwrap() = Some(content);
                    let _ = editor.update(cx, |_, cx| cx.notify());
                }
            }
        });
        Self {
            cancelled,
            result,
            _task: task,
        }
    }

    pub(super) fn take_result(&self) -> Option<InputContent> {
        self.result.lock().unwrap().take()
    }
}

impl Drop for PendingProjection {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

// GPUI validates token boundaries from the start of the source string. Bound the
// synchronous work by both the number of markers and their distance into the note.
pub(super) fn needs_background(markers: &[&Replacement]) -> bool {
    markers
        .last()
        .is_some_and(|marker| marker.range.end.saturating_mul(markers.len()) > 1_000_000)
}

pub(super) fn build<'a>(
    source: SharedString,
    markers: impl IntoIterator<Item = &'a Replacement>,
    cancelled: &AtomicBool,
) -> Option<InputContent> {
    let mut content = InputContent::new(source.clone());
    for marker in markers {
        if cancelled.load(Ordering::Relaxed) {
            return None;
        }
        let token = InlineToken::new(
            marker.label.clone(),
            source[marker.range.clone()].to_owned(),
        );
        // A combining character can make a Markdown delimiter part of a grapheme.
        if let Ok(next) = content.clone().with_token(marker.range.clone(), token) {
            content = next;
        }
    }
    Some(content)
}
