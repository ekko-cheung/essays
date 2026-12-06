mod graphics;
mod parse;
mod projection;

use gpui_kit::{
    Bounds, ContentMask, Context, Entity, EntityInputHandler, FontStyle, FontWeight,
    HighlightStyle, Hsla, IntoElement, SharedString, StrikethroughStyle, Styled, UnderlineStyle,
    Window,
    base::input::{InputContent, Rope, RopeExt, TextDecoration},
    canvas,
    component::{
        ActiveTheme,
        highlighter::{HighlightTheme, SyntaxHighlighter},
        input::TextareaState,
    },
    fill, point, px,
};
use graphics::{GraphicPlacement, GraphicRequest, GraphicTheme, MarkdownGraphic};
use markdown::mdast::AlignKind;
use projection::PendingProjection;
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    sync::{Arc, atomic::AtomicBool},
};
use tree_sitter::{InputEdit, Point};

const VIEWPORT_MARGIN: usize = 32;

#[derive(Default)]
pub(super) struct LivePreview {
    source: SharedString,
    dirty: bool,
    edit: Option<InputEdit>,
    inline: Layer,
    blocks: Layer,
    paragraphs: Vec<Range<usize>>,
    code_blocks: Vec<CodeBlock>,
    code_highlighter: Option<SyntaxHighlighter>,
    code_theme: Option<Arc<HighlightTheme>>,
    code_decorations: Vec<TextDecoration>,
    comment_gaps: Vec<Replacement>,
    selection: Range<usize>,
    viewport: Range<usize>,
    ready: bool,
    pending_projection: Option<PendingProjection>,
    decorations: Vec<TextDecoration>,
    block_rows: Arc<HashMap<usize, TableRow>>,
    graphics: Arc<Vec<GraphicPlacement>>,
    graphic_assets: HashSet<GraphicRequest>,
    graphic_theme: Option<GraphicTheme>,
    colors: Option<[Hsla; 4]>,
    scroll_y: f64,
}

#[derive(Default)]
struct Layer {
    elements: Vec<PreviewElement>,
    // Nested ranges can end after subsequent elements, so index their maximum end.
    ends: Vec<usize>,
    active: Vec<usize>,
}

struct PreviewElement {
    source: Range<usize>,
    mark: Option<(Range<usize>, Mark)>,
    replacements: Vec<Replacement>,
    graphic: Option<Arc<MarkdownGraphic>>,
}

#[derive(Clone)]
struct Replacement {
    range: Range<usize>,
    label: SharedString,
    row: Option<TableRow>,
}

#[derive(Clone)]
pub(super) struct TableRow {
    pub(super) cells: Vec<SharedString>,
    pub(super) alignment: Arc<[AlignKind]>,
    pub(super) header: bool,
}

impl Layer {
    fn index(&mut self) {
        self.elements.sort_by_key(|element| element.source.start);
        self.ends = self
            .elements
            .iter()
            .scan(0, |end, element| {
                *end = (*end).max(element.source.end);
                Some(*end)
            })
            .collect();
        self.active.clear();
    }

    fn intersecting(&self, range: &Range<usize>) -> Range<usize> {
        self.ends.partition_point(|end| *end < range.start)
            ..self
                .elements
                .partition_point(|element| element.source.start <= range.end)
    }

    fn activate(&mut self, selection: &Range<usize>, viewport: &Range<usize>) -> bool {
        let visible = self.intersecting(viewport);
        let active = self.intersecting(selection);
        let next = (active.start.max(visible.start)..active.end.min(visible.end))
            .filter(|&id| intersects(&self.elements[id].source, selection))
            .collect::<Vec<_>>();
        if next == self.active {
            return false;
        }
        self.active = next;
        true
    }

    fn inactive(&self, viewport: &Range<usize>) -> impl Iterator<Item = &PreviewElement> {
        self.intersecting(viewport)
            .filter(|id| self.active.binary_search(id).is_err())
            .map(|id| &self.elements[id])
    }
}

impl PreviewElement {
    fn new(source: Range<usize>) -> Self {
        Self {
            source,
            mark: None,
            replacements: Vec::new(),
            graphic: None,
        }
    }

    fn replace(&mut self, range: Range<usize>, label: impl Into<SharedString>, source: &str) {
        if let Some(marker) = source.get(range.clone())
            && !marker.is_empty()
            && !marker
                .chars()
                .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
        {
            self.replacements.push(Replacement {
                range,
                label: label.into(),
                row: None,
            });
        }
    }

    fn shift(&mut self, delta: isize) {
        shift(&mut self.source, delta);
        if let Some((range, _)) = &mut self.mark {
            shift(range, delta);
        }
        for replacement in &mut self.replacements {
            shift(&mut replacement.range, delta);
        }
    }
}

fn shift(range: &mut Range<usize>, delta: isize) {
    range.start = range.start.checked_add_signed(delta).unwrap();
    range.end = range.end.checked_add_signed(delta).unwrap();
}

fn intersects(source: &Range<usize>, selection: &Range<usize>) -> bool {
    source.start <= selection.end && selection.start <= source.end
}

struct CodeBlock {
    source: Range<usize>,
    body: Range<usize>,
    fences: Vec<Range<usize>>,
    language: Option<SharedString>,
    toolbar: Option<CodeToolbar>,
}

#[derive(Clone)]
pub(super) struct CodeToolbar {
    pub(super) language: Option<SharedString>,
    pub(super) code: SharedString,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Mark {
    Bold,
    Italic,
    Strike,
    Link,
    Code,
    Quote,
    Highlight,
}

impl LivePreview {
    pub(super) fn invalidate(&mut self) {
        self.dirty = true;
        self.edit = None;
        self.pending_projection = None;
    }

    pub(super) fn document_edited(&mut self, edits: &[(gpui_kit::base::input::InputEdit, Rope)]) {
        let edit = match edits {
            [(edit, _)] if !self.dirty => {
                let point = |p: gpui_kit::base::input::Point| Point::new(p.row, p.column);
                Some(InputEdit {
                    start_byte: edit.start_byte,
                    old_end_byte: edit.old_end_byte,
                    new_end_byte: edit.new_end_byte,
                    start_position: point(edit.start_position),
                    old_end_position: point(edit.old_end_position),
                    new_end_position: point(edit.new_end_position),
                })
            }
            _ => None,
        };
        self.dirty = true;
        self.edit = edit;
    }

    pub(super) fn table_rows(&self) -> Arc<HashMap<usize, TableRow>> {
        self.block_rows.clone()
    }

    pub(super) fn code_toolbars(&self) -> HashMap<usize, CodeToolbar> {
        let first = self
            .code_blocks
            .partition_point(|block| block.source.start < self.viewport.start);
        self.code_blocks[first..]
            .iter()
            .take_while(|block| block.source.start < self.viewport.end)
            .filter_map(|block| Some((block.source.start, block.toolbar.clone()?)))
            .collect()
    }

    pub(super) fn graphics(&self) -> Arc<Vec<GraphicPlacement>> {
        self.graphics.clone()
    }

    pub(super) fn graphic_worker() -> bool {
        graphics::worker_main()
    }

    pub(super) fn activate_token(
        state: &mut TextareaState,
        id: &str,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<TextareaState>,
    ) {
        if state.marked_text_range(window, cx).is_some()
            || !state
                .tokens()
                .iter()
                .any(|span| span.range() == range && span.token().id().as_ref() == id)
        {
            return;
        }
        if matches!(id, "☐" | "☑") && state.is_editable() {
            // Edit only the checkbox character. The list marker and spacing stay intact.
            let marker = state.text().slice(range.clone()).to_string();
            if let Some(at) = marker.rfind('[') {
                let selection = state.selected_range();
                let reversed = state.is_selection_reversed();
                // An edit strictly inside an atomic token would otherwise replace the whole token.
                if state
                    .set_tokens(InputContent::new(state.value()), cx)
                    .is_err()
                {
                    return;
                }
                let start = range.start + at + 1;
                state.set_selected_range(start..start + 1, cx);
                state.replace(if id == "☑" { " " } else { "x" }, window, cx);
                state.set_selected_range_with_direction(selection, reversed, cx);
            }
        } else {
            state.set_selected_range(range.start..range.start, cx);
        }
        state.focus(window, cx);
    }

    pub(super) fn update(
        &mut self,
        state: &mut TextareaState,
        window: &mut Window,
        cx: &mut Context<TextareaState>,
    ) -> bool {
        let scroll_y = state.scroll_y_f64();
        let scrolled = self.scroll_y != scroll_y
            && (!self.code_blocks.is_empty() || !self.graphics.is_empty());
        self.scroll_y = scroll_y;
        if state.marked_text_range(window, cx).is_some() {
            return scrolled;
        }

        let source_changed = self.dirty || !self.ready;
        let edit = self.edit.take();
        if source_changed {
            let source = state.value();
            if !edit.is_some_and(|edit| self.reparse_paragraph(&source, edit)) {
                self.parse_document(&source);
            }
            self.source = source;
            self.dirty = false;
            self.ready = true;
        }

        let text = state.text();
        let selection = state.selected_range();
        let visible = Self::visible_bytes(state);
        let viewport_changed = source_changed
            || visible.start < self.viewport.start
            || visible.end > self.viewport.end;
        if viewport_changed {
            let first = text
                .offset_to_point(visible.start)
                .row
                .saturating_sub(VIEWPORT_MARGIN);
            let last = text.offset_to_point(visible.end).row + VIEWPORT_MARGIN + 1;
            self.viewport = text.line_start_offset(first)..text.line_start_offset(last);
        }
        let selection_changed = self.selection != selection;
        self.selection = selection;
        let refresh_selection = selection_changed || viewport_changed;
        let inline_changed =
            refresh_selection && self.inline.activate(&self.selection, &self.viewport);
        let blocks_changed =
            refresh_selection && self.blocks.activate(&self.selection, &self.viewport);
        let theme = cx.theme();
        let graphic_theme = GraphicTheme::new(!theme.is_dark(), theme.foreground);
        let code_theme = super::theme::markdown_code_theme(theme.is_dark());
        let code_theme_changed = self
            .code_theme
            .as_ref()
            .is_none_or(|previous| !Arc::ptr_eq(previous, &code_theme));
        let colors = [
            theme.link,
            super::theme::markdown_code_background(cx),
            if theme.is_dark() {
                theme.secondary_foreground
            } else {
                theme.muted_foreground
            },
            theme.warning.opacity(0.25),
        ];
        let graphic_theme_changed = self.graphic_theme != Some(graphic_theme);
        if viewport_changed || graphic_theme_changed {
            let requested = self
                .blocks
                .intersecting(&self.viewport)
                .filter_map(|id| self.blocks.elements[id].graphic.clone())
                .map(|graphic| GraphicRequest::new(graphic, graphic_theme))
                .collect::<HashSet<_>>();
            for stale in self.graphic_assets.difference(&requested) {
                cx.remove_asset::<graphics::GraphicAsset>(stale);
            }
            self.graphic_assets = requested;
            self.graphic_theme = Some(graphic_theme);
        }
        if viewport_changed || blocks_changed || graphic_theme_changed {
            self.graphics = Arc::new(
                self.blocks
                    .inactive(&self.viewport)
                    .filter_map(|element| {
                        Some(GraphicPlacement {
                            source: element.source.clone(),
                            request: GraphicRequest::new(element.graphic.clone()?, graphic_theme),
                        })
                    })
                    .collect(),
            );
        }
        if viewport_changed || code_theme_changed {
            if source_changed || self.code_highlighter.is_none() {
                self.update_code_highlighter(state.text(), edit);
            }
            self.code_decorations = self.code_styles(&self.viewport, &code_theme);
            let comment = code_theme.style("comment").and_then(|style| style.color);
            self.comment_gaps = self
                .code_decorations
                .iter()
                .filter(|decoration| decoration.style.color == comment)
                .filter_map(|decoration| comment_gap(&self.source, decoration.range.start))
                .collect();
            self.code_theme = Some(code_theme);
        }
        if viewport_changed || inline_changed || code_theme_changed || self.colors != Some(colors) {
            self.colors = Some(colors);
            self.decorations = self.decorations_for_preview(colors);
            self.decorations
                .extend(self.code_decorations.iter().cloned());
        }
        let tokens_changed = viewport_changed || inline_changed || blocks_changed;
        let projected = if tokens_changed {
            self.pending_projection = None;
            self.project_tokens(state, cx);
            false
        } else if let Some(content) = self
            .pending_projection
            .as_ref()
            .and_then(PendingProjection::take_result)
        {
            self.pending_projection = None;
            Self::install_tokens(state, content, cx);
            true
        } else {
            false
        };

        if state.decorations() != self.decorations {
            state.set_decorations(self.decorations.clone(), cx);
        }
        tokens_changed
            || projected
            || scrolled
            || graphic_theme_changed
            || (selection_changed && !self.code_blocks.is_empty())
    }

    fn project_tokens(&mut self, state: &mut TextareaState, cx: &mut Context<TextareaState>) {
        let markers = self.replacements_in_viewport(&self.viewport);
        let rows = Arc::new(
            markers
                .iter()
                .filter_map(|marker| Some((marker.range.start, marker.row.as_ref()?.clone())))
                .collect(),
        );
        let token_matches = |span: &gpui_kit::base::input::InlineTokenSpan,
                             marker: &Replacement| {
            span.range() == marker.range
                && span.token().id() == &marker.label
                && span.token().text().as_ref() == &self.source[marker.range.clone()]
        };
        let tokens_match = state
            .tokens()
            .iter()
            .zip(&markers)
            .all(|(span, marker)| token_matches(span, marker))
            && state.tokens().len() == markers.len();
        if !tokens_match {
            if projection::needs_background(&markers) {
                let outdated = state.tokens().iter().any(|span| {
                    let range = span.range();
                    intersects(&range, &self.selection)
                        && markers
                            .binary_search_by_key(&range.start, |marker| marker.range.start)
                            .ok()
                            .is_none_or(|index| !token_matches(span, markers[index]))
                });
                // Reveal source immediately if an old token is under the new caret.
                if outdated {
                    let _ = state.set_tokens(InputContent::new(self.source.clone()), cx);
                }
                self.pending_projection =
                    Some(PendingProjection::spawn(self.source.clone(), &markers, cx));
            } else {
                let content =
                    projection::build(self.source.clone(), markers, &AtomicBool::new(false))
                        .unwrap();
                Self::install_tokens(state, content, cx);
            }
        }
        self.block_rows = rows;
    }

    fn install_tokens(
        state: &mut TextareaState,
        content: InputContent,
        cx: &mut Context<TextareaState>,
    ) {
        if matches!(
            state.set_tokens(content, cx),
            Err(gpui_kit::base::input::InlineTokenError::SplitsSelection)
        ) {
            // A secondary cursor can be inside a marker that was visible before this update.
            let _ = state.set_tokens(InputContent::new(state.value()), cx);
        }
    }

    fn visible_bytes(state: &TextareaState) -> Range<usize> {
        let text = state.text();
        let visible = state.visible_row_range().unwrap_or(0..VIEWPORT_MARGIN);
        text.line_start_offset(visible.start)..text.line_start_offset(visible.end)
    }

    pub(super) fn viewport_overlay(
        &self,
        editor: &Entity<TextareaState>,
    ) -> Option<impl IntoElement + use<>> {
        let viewport_bytes = self.viewport.clone();
        let first = self
            .code_blocks
            .partition_point(|block| block.source.end <= viewport_bytes.start);
        let ranges: Vec<_> = self.code_blocks[first..]
            .iter()
            .take_while(|block| block.source.start < viewport_bytes.end)
            .map(|block| block.preview_range(&self.selection))
            .collect();
        let editor = editor.clone();
        let graphics = self.graphics.clone();
        // Paint behind the textarea, after its prepaint has published the current layout.
        Some(
            canvas(
                |_, _, _| (),
                move |bounds, (), window, cx| {
                    let state = editor.read(cx);
                    let bytes = Self::visible_bytes(state);
                    if bytes.start < viewport_bytes.start || bytes.end > viewport_bytes.end {
                        let editor = editor.downgrade();
                        window.on_next_frame(move |window, cx| {
                            let _ = editor.update(cx, |state, cx| {
                                if state.marked_text_range(window, cx).is_none() {
                                    cx.notify();
                                }
                            });
                        });
                    }
                    let Some(visible) = state.visible_row_range() else {
                        return;
                    };
                    let text = state.text();
                    let previous_start = text.line_start_offset(visible.start.saturating_sub(1));
                    let visible_end = text.line_start_offset(visible.end);
                    let first_graphic =
                        graphics.partition_point(|block| block.source.end <= previous_start);
                    let visible_graphics = graphics[first_graphic..]
                        .iter()
                        .take_while(|block| block.source.start < visible_end)
                        .filter(|block| {
                            let tokens = state.tokens();
                            let start = block.source.start.max(previous_start);
                            let first = tokens.partition_point(|span| span.range().start < start);
                            tokens[first..]
                                .iter()
                                .take_while(|span| span.range().start < block.source.end)
                                .any(|span| span.token().id().as_ref() == "graphic")
                        })
                        .collect::<Vec<_>>();
                    let visible_graphics = visible_graphics
                        .into_iter()
                        .filter_map(|block| Some((block, block.image(window, cx)?)))
                        .collect::<Vec<_>>();
                    let state = editor.read(cx);
                    let input_bounds = state.input_bounds();
                    let padding_x = px(10.);
                    let padding_y = px(6.);
                    let viewport = bounds.intersect(&Bounds::from_corners(
                        point(
                            input_bounds.left() - padding_x,
                            input_bounds.top() - padding_y,
                        ),
                        point(
                            input_bounds.right() + padding_x,
                            input_bounds.bottom() + padding_y,
                        ),
                    ));
                    let color = super::theme::markdown_code_background(cx);
                    let border = super::theme::markdown_code_border(cx);
                    let text = state.text();
                    let first_block = ranges.partition_point(|range| range.end <= previous_start);
                    window.with_content_mask(Some(ContentMask { bounds: viewport }), |window| {
                        for range in ranges[first_block..]
                            .iter()
                            .take_while(|range| range.start < visible_end)
                        {
                            let first = text.offset_to_point(range.start).row;
                            let last = text.offset_to_point(range.end.saturating_sub(1)).row;
                            let start = text.line_start_offset(first);
                            let end = text.line_end_offset(last);
                            let top = state
                                .range_to_bounds(&(start..start))
                                .map_or(viewport.top(), |row| row.top());
                            let bottom = if last < visible.start {
                                let start = text.line_start_offset(visible.start);
                                let Some(row) = state.range_to_bounds(&(start..start)) else {
                                    continue;
                                };
                                row.top()
                            } else {
                                state
                                    .range_to_bounds(&(end..end))
                                    .map_or(viewport.bottom(), |row| row.bottom())
                            };
                            if bottom + padding_y <= viewport.top() {
                                continue;
                            }
                            let rect = Bounds::from_corners(
                                point(viewport.left(), top - padding_y),
                                point(viewport.right(), bottom + padding_y),
                            );
                            window.paint_quad(
                                fill(rect, color)
                                    .border_widths(px(1.))
                                    .border_color(border)
                                    .corner_radii(px(6.)),
                            );
                        }
                        for (block, image) in visible_graphics {
                            block.paint(state, &visible, input_bounds, image, window);
                        }
                    });
                },
            )
            .absolute()
            .inset_0(),
        )
    }

    fn decorations_for_preview(
        &self,
        [link, code, quote, highlight]: [Hsla; 4],
    ) -> Vec<TextDecoration> {
        self.inline
            .inactive(&self.viewport)
            .filter_map(|element| element.mark.as_ref())
            .map(|(range, mark)| {
                let style = match mark {
                    Mark::Bold => HighlightStyle {
                        font_weight: Some(FontWeight::BOLD),
                        ..Default::default()
                    },
                    Mark::Italic => HighlightStyle {
                        font_style: Some(FontStyle::Italic),
                        ..Default::default()
                    },
                    Mark::Strike => HighlightStyle {
                        strikethrough: Some(StrikethroughStyle {
                            thickness: px(1.),
                            ..Default::default()
                        }),
                        ..Default::default()
                    },
                    Mark::Link => HighlightStyle {
                        color: Some(link),
                        underline: Some(UnderlineStyle {
                            thickness: px(1.),
                            ..Default::default()
                        }),
                        ..Default::default()
                    },
                    Mark::Code => HighlightStyle {
                        background_color: Some(code),
                        ..Default::default()
                    },
                    Mark::Quote => HighlightStyle {
                        color: Some(quote),
                        ..Default::default()
                    },
                    Mark::Highlight => HighlightStyle {
                        background_color: Some(highlight),
                        ..Default::default()
                    },
                };
                TextDecoration::new(range.clone(), style)
            })
            .collect()
    }

    fn update_code_highlighter(&mut self, text: &Rope, edit: Option<InputEdit>) {
        if !self
            .code_blocks
            .iter()
            .any(|block| block.language.is_some() && !block.body.is_empty())
        {
            self.code_highlighter = None;
            return;
        }

        let edit = edit.filter(|_| self.code_highlighter.is_some());
        let highlighter = self
            .code_highlighter
            .get_or_insert_with(|| SyntaxHighlighter::new("markdown"));
        let old_text = highlighter.text();
        if old_text == text {
            return;
        }
        let end_point = |text: &Rope| {
            let end = text.offset_to_point(text.len());
            Point::new(end.row, end.column)
        };
        let edit = edit
            .filter(|edit| {
                old_text
                    .len()
                    .checked_sub(edit.old_end_byte)
                    .and_then(|tail| tail.checked_add(edit.new_end_byte))
                    == Some(text.len())
            })
            .unwrap_or_else(|| InputEdit {
                start_byte: 0,
                old_end_byte: old_text.len(),
                new_end_byte: text.len(),
                start_position: Point::new(0, 0),
                old_end_position: end_point(old_text),
                new_end_position: end_point(text),
            });
        highlighter.update(Some(edit), text, None);
    }

    fn code_styles(&self, viewport: &Range<usize>, theme: &HighlightTheme) -> Vec<TextDecoration> {
        let Some(highlighter) = &self.code_highlighter else {
            return Vec::new();
        };
        if viewport.is_empty() {
            return Vec::new();
        }
        // The Markdown grammar injects each fence's language at source offsets.
        highlighter
            .styles(viewport, theme)
            .into_iter()
            .filter(|(_, style)| *style != HighlightStyle::default())
            .flat_map(|(range, style)| {
                let first = self
                    .code_blocks
                    .partition_point(|block| block.body.end <= range.start);
                self.code_blocks[first..]
                    .iter()
                    .take_while(move |block| block.body.start < range.end)
                    .filter(|block| block.language.is_some() && !block.body.is_empty())
                    .map(move |block| {
                        TextDecoration::new(
                            range.start.max(block.body.start)..range.end.min(block.body.end),
                            style,
                        )
                    })
            })
            .collect()
    }

    fn replacements_in_viewport(&self, viewport: &Range<usize>) -> Vec<&Replacement> {
        let replacements = |element: &PreviewElement| {
            let start = element
                .replacements
                .partition_point(|marker| marker.range.end <= viewport.start);
            let end = element
                .replacements
                .partition_point(|marker| marker.range.start < viewport.end);
            start..end
        };
        let mut markers = self
            .blocks
            .inactive(viewport)
            .chain(self.inline.inactive(viewport))
            .flat_map(|element| element.replacements[replacements(element)].iter())
            .chain(self.comment_gaps.iter().filter(|gap| {
                let index = self
                    .code_blocks
                    .partition_point(|block| block.body.end <= gap.range.start);
                self.code_blocks.get(index).is_some_and(|block| {
                    block.body.contains(&gap.range.start) && !block.is_editing(&self.selection)
                })
            }))
            .collect::<Vec<_>>();
        // A block replacement owns any inline markers inside it. Add in source order.
        markers.sort_by_key(|marker| (marker.range.start, std::cmp::Reverse(marker.range.end)));
        let mut end = 0;
        markers.retain(|marker| {
            if marker.range.start < end {
                return false;
            }
            end = marker.range.end;
            true
        });
        markers
    }
}

fn comment_gap(source: &str, start: usize) -> Option<Replacement> {
    let opener = ["//", "/*", "#", "--"]
        .into_iter()
        .find(|opener| source[start..].starts_with(opener))?;
    let prefix = source[..start].rsplit('\n').next()?;
    if prefix.trim().is_empty() || prefix.ends_with('\t') || prefix.ends_with("  ") {
        return None;
    }
    let label = if prefix.ends_with(' ') {
        "comment-gap-1"
    } else {
        "comment-gap-2"
    };
    Some(Replacement {
        range: start..start + opener.len(),
        label: label.into(),
        row: None,
    })
}

impl CodeBlock {
    fn is_editing(&self, editing: &Range<usize>) -> bool {
        intersects(&self.source, editing)
    }

    fn preview_range(&self, editing: &Range<usize>) -> Range<usize> {
        if self.is_editing(editing) || self.body.is_empty() {
            self.source.clone()
        } else {
            let start = if self.toolbar.is_some() {
                self.source.start
            } else {
                self.body.start
            };
            start..self.body.end
        }
    }

    fn new(range: Range<usize>, code: &markdown::mdast::Code, source: &str) -> Self {
        let raw = &source[range.clone()];
        let mut block = Self {
            source: range.clone(),
            body: range.clone(),
            fences: Vec::new(),
            language: code.lang.clone().map(Into::into),
            toolbar: None,
        };
        let Some(marker) = raw
            .bytes()
            .next()
            .filter(|byte| matches!(byte, b'`' | b'~'))
        else {
            return block;
        };
        let fence_len = raw.bytes().take_while(|byte| *byte == marker).count();
        if fence_len < 3 {
            return block;
        }

        let opening_end = raw.find('\n').unwrap_or(raw.len());
        let opener = raw[..opening_end].trim_end_matches(['\r', ' ', '\t']);
        block.add_fence(range.start..range.start + opener.len(), source);
        let line_start = source[..range.start].rfind('\n').map_or(0, |at| at + 1);
        if source[line_start..range.start].trim().is_empty()
            && !raw[..opening_end].trim_end_matches('\r').contains('\t')
            && opening_end < raw.len()
        {
            block.toolbar = Some(CodeToolbar {
                language: block.language.clone(),
                code: code.value.clone().into(),
            });
        }
        block.body.start = (range.start + opening_end + 1).min(range.end);
        let after_opening = &source[block.body.start..range.end];
        let body_lines = if code.value.is_empty() {
            0
        } else {
            code.value.split('\n').count()
        };
        if !after_opening.ends_with('\n') && after_opening.split('\n').count() > body_lines {
            let last_start = after_opening
                .rfind('\n')
                .map_or(block.body.start, |at| block.body.start + at + 1);
            let last = source[last_start..range.end].trim_end_matches(['\r', ' ', '\t']);
            let closing_len = last
                .bytes()
                .rev()
                .take_while(|byte| *byte == marker)
                .count();
            if closing_len >= fence_len {
                let closing_end = last_start + last.len();
                block.add_fence(closing_end - closing_len..closing_end, source);
                block.body.end = last_start;
            }
        }
        block
    }

    fn add_fence(&mut self, range: Range<usize>, source: &str) {
        // Inline tokens cannot span control characters, including tabs in info strings.
        let separator = |c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}');
        let mut start = range.start;
        for chunk in source[range].split_inclusive(separator) {
            let part = chunk.trim_end_matches(separator);
            if !part.is_empty() {
                self.fences.push(start..start + part.len());
            }
            start += chunk.len();
        }
    }
}

pub(super) fn interactive_token(
    widget: gpui_kit::Div,
    token: &gpui_kit::base::input::InlineTokenContext,
    editor: &Entity<TextareaState>,
) -> gpui_kit::AnyElement {
    use gpui_kit::{
        AccessibleAction, App, InteractiveElement, MouseButton, Role, StatefulInteractiveElement,
    };

    let label = token.token().id();
    let action = match label.as_ref() {
        "☐" => "Check task",
        "☑" => "Uncheck task",
        "table" => "Edit Markdown table",
        "graphic" => "Edit Markdown graphic",
        label if label.starts_with("image:") => "Edit Markdown image",
        _ => return widget.into_any_element(),
    };
    let range = token.range();
    let start = range.start;
    let editor = editor.clone();
    let label = label.clone();
    let activate = move |window: &mut Window, cx: &mut App| {
        editor.update(cx, |state, cx| {
            LivePreview::activate_token(state, &label, range.clone(), window, cx);
        });
    };
    let accessible = activate.clone();
    widget
        .id(("preview-widget", start))
        .cursor_pointer()
        .role(Role::Button)
        .aria_label(action)
        .on_mouse_down(MouseButton::Left, |event, window, _| {
            // Keep the preview in place while the click is in progress.
            if !event.modifiers.shift && !event.modifiers.alt {
                window.prevent_default();
            }
        })
        .on_click(move |event, window, cx| {
            let modifiers = event.modifiers();
            if !modifiers.shift && !modifiers.alt {
                activate(window, cx);
            }
        })
        .on_a11y_action(AccessibleAction::Click, move |_, window, cx| {
            accessible(window, cx);
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(source: &str) -> LivePreview {
        let mut preview = LivePreview::default();
        preview.parse_document(source);
        preview.source = source.to_owned().into();
        preview
    }

    fn content(preview: &mut LivePreview, selection: Range<usize>) -> InputContent {
        let viewport = 0..preview.source.len();
        preview.inline.activate(&selection, &viewport);
        preview.blocks.activate(&selection, &viewport);
        let markers = preview.replacements_in_viewport(&viewport);
        projection::build(preview.source.clone(), markers, &AtomicBool::new(false)).unwrap()
    }

    fn markers(content: &InputContent) -> Vec<&str> {
        content
            .tokens()
            .iter()
            .map(|span| span.token().text().as_ref())
            .collect()
    }

    struct TestWindow;

    impl gpui::Render for TestWindow {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            gpui::div()
        }
    }

    #[gpui::test]
    fn composing_chinese_preserves_preview_until_commit(cx: &mut gpui::TestAppContext) {
        use gpui::AppContext as _;

        cx.update(gpui_kit::init);
        let handle = cx.add_window(|_, _| TestWindow);
        handle
            .update(cx, |_, window, cx| {
                let editor = cx.new(|cx| {
                    TextareaState::new(window, cx).default_value("Start **bold** and - [ ] task")
                });
                editor.update(cx, |state, cx| {
                    let mut preview = LivePreview::default();
                    state.set_selected_range(5..5, cx);
                    preview.update(state, window, cx);
                    assert_eq!(state.tokens().len(), 2);

                    state.replace_and_mark_text_in_range(None, "ni", Some(2..2), window, cx);
                    let composing_tokens = state.tokens().to_vec();
                    assert!(state.marked_text_range(window, cx).is_some());
                    preview.update(state, window, cx);
                    assert_eq!(state.tokens(), composing_tokens);

                    state.replace_text_in_range(None, "你", window, cx);
                    preview.invalidate();
                    preview.update(state, window, cx);
                    assert!(state.marked_text_range(window, cx).is_none());
                    assert_eq!(state.value(), "Start你 **bold** and - [ ] task");
                    assert_eq!(state.tokens().len(), 2);
                });
            })
            .unwrap();
    }

    #[gpui::test]
    fn inline_comment_spacing_is_only_a_preview_decoration(cx: &mut gpui::TestAppContext) {
        use gpui::AppContext as _;

        cx.update(gpui_kit::init);
        let source = "Notes\n\n~~~go\nif true { return } // 排空\n~~~";
        let handle = cx.add_window(|_, _| TestWindow);
        handle
            .update(cx, |_, window, cx| {
                let editor = cx.new(|cx| TextareaState::new(window, cx).default_value(source));
                editor.update(cx, |state, cx| {
                    let mut preview = LivePreview::default();
                    preview.update(state, window, cx);
                    let start = source.find("//").unwrap();
                    assert!(state.tokens().iter().any(|span| {
                        span.range() == (start..start + 2)
                            && span.token().id().as_ref() == "comment-gap-1"
                            && span.token().text().as_ref() == "//"
                    }));
                    assert_eq!(state.value(), source);
                    let at = source.find("true").unwrap();
                    state.set_selected_range(at..at, cx);
                    preview.update(state, window, cx);
                    assert!(state.tokens().is_empty());
                    assert_eq!(state.value(), source);
                });
            })
            .unwrap();
    }

    #[gpui::test]
    fn toggling_task_changes_only_the_check_marker(cx: &mut gpui::TestAppContext) {
        use gpui::AppContext as _;

        cx.update(gpui_kit::init);
        let handle = cx.add_window(|_, _| TestWindow);
        handle
            .update(cx, |_, window, cx| {
                let editor = cx.new(|cx| {
                    TextareaState::new(window, cx).default_value(
                        "Notes

20.  [X] 任务",
                    )
                });
                editor.update(cx, |state, cx| {
                    let mut preview = LivePreview::default();
                    preview.update(state, window, cx);
                    let span = state.tokens().first().unwrap().clone();
                    LivePreview::activate_token(state, span.token().id(), span.range(), window, cx);

                    assert_eq!(
                        state.value(),
                        "Notes

20.  [ ] 任务"
                    );
                    assert_eq!(state.selected_range(), 0..0);
                });
            })
            .unwrap();
    }

    struct MountedPreview {
        editor: Entity<TextareaState>,
        preview: LivePreview,
        _updates: gpui::Subscription,
    }

    impl gpui::Render for MountedPreview {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            use gpui::ParentElement as _;
            use gpui_kit::component::input::Textarea;
            let editor = self.editor.clone();
            Textarea::new(&editor)
                .size_full()
                .token(move |token, _, _| {
                    let row = gpui::div().w(px(120.)).h(token.line_height()).child("Cell");
                    interactive_token(row, token, &editor)
                })
        }
    }

    #[gpui::test]
    fn clicking_a_preview_row_places_the_caret_in_markdown(cx: &mut gpui::TestAppContext) {
        use gpui::{AppContext as _, Modifiers};
        let source = "Notes\n\n| Header |\n| --- |\n| Row |";
        cx.update(gpui_kit::init);
        let (view, cx) = cx.add_window_view(|window, cx| {
            let editor = cx.new(|cx| TextareaState::new(window, cx).default_value(source));
            let mut preview = LivePreview::default();
            editor.update(cx, |state, cx| {
                preview.update(state, window, cx);
            });
            let _updates = cx.observe_in(
                &editor,
                window,
                |view: &mut MountedPreview, editor, window, cx| {
                    editor.update(cx, |state, cx| {
                        view.preview.update(state, window, cx);
                    });
                },
            );
            MountedPreview {
                editor,
                preview,
                _updates,
            }
        });

        let start = source.find("| Row").unwrap();
        let position = cx.update(|window, cx| {
            let _ = window.draw(cx);
            let editor = view.read(cx).editor.read(cx);
            let bounds = editor.range_to_bounds(&(start..start)).unwrap();
            point(
                bounds.left() + px(10.),
                bounds.top() + bounds.size.height / 2.,
            )
        });
        cx.simulate_mouse_move(position, None, Modifiers::default());
        cx.simulate_click(position, Modifiers::default());
        let editor = view.read_with(cx, |view, _| view.editor.clone());
        editor.read_with(cx, |state, _| {
            assert_eq!(state.selected_range(), start..start);
            assert!(state.tokens().is_empty());
            assert_eq!(state.value(), source);
        });
        editor.update(cx, |state, cx| {
            state.set_selected_range(0..source.len(), cx)
        });
        cx.dispatch_action(gpui_kit::base::input::Copy);
        cx.update(|_, cx| {
            assert_eq!(
                cx.read_from_clipboard()
                    .and_then(|item| item.text())
                    .as_deref(),
                Some(source)
            );
        });
    }

    #[test]
    fn selection_reveals_only_intersecting_elements_and_preserves_source() {
        let source =
            "# 标题\n\n**你好** [链接](https://example.com) ~~旧~~ `code` ==高亮==\n\n- [x] 完成\n";
        let mut preview = parse(source);
        let start = source.find("你好").unwrap();
        let snapshot = content(&mut preview, start..start);
        assert_eq!(snapshot.text().as_ref(), source);
        assert_eq!(
            markers(&snapshot),
            [
                "# ",
                "[",
                "](https://example.com)",
                "~~",
                "~~",
                "`",
                "`",
                "==",
                "==",
                "- [x]"
            ]
        );

        let end = source.find("旧").unwrap();
        let snapshot = content(&mut preview, start..end + "旧".len());
        assert_eq!(markers(&snapshot), ["# ", "`", "`", "==", "==", "- [x]"]);
    }

    #[test]
    fn image_and_table_expand_independently_and_keep_source() {
        let image = "![Image](<pic/example.png>)";
        let source = format!("Before {image} **bold**\n\n| A | B |\n| :- | -: |\n| c | d |");
        let mut preview = parse(&source);
        let snapshot = content(&mut preview, 0..0);
        assert_eq!(snapshot.text().as_ref(), source);
        let token = snapshot.tokens()[0].token();
        assert_eq!(token.id().as_ref(), "image:pic/example.png");
        assert_eq!(token.text().as_ref(), image);
        assert_eq!(
            markers(&snapshot)[3..],
            ["| A | B |", "| :- | -: |", "| c | d |"]
        );

        let at = source.find(image).unwrap();
        let snapshot = content(&mut preview, at..at);
        assert_eq!(&markers(&snapshot)[..2], ["**", "**"]);
        let at = source.find("| c").unwrap();
        let snapshot = content(&mut preview, at..at);
        assert_eq!(markers(&snapshot), [image, "**", "**"]);
    }

    #[test]
    fn escaped_markup_and_fenced_code_keep_their_source() {
        let source = "\\*literal\\* \\==literal==\n\n```markdown\n**literal**\n```";
        let mut preview = parse(source);
        let cursor = source.find("literal**").unwrap();
        assert!(content(&mut preview, cursor..cursor).tokens().is_empty());
        assert!(preview.inline.elements.is_empty());
        assert_eq!(
            &source[preview.code_blocks[0].body.clone()],
            "**literal**\n"
        );
    }

    #[test]
    fn code_preview_hides_only_inactive_fences_and_keeps_source() {
        let source =
            "Notes\r\n\r\n> ~~~~js\r\n> const a = 1;\r\n> ~~~~  \r\n\r\n```rust\nlast line";
        let mut preview = parse(source);
        let snapshot = content(&mut preview, 0..0);
        assert_eq!(snapshot.text().as_ref(), source);
        let hidden = |snapshot: &InputContent| {
            snapshot
                .tokens()
                .iter()
                .filter(|span| span.token().id().as_ref() == "hide")
                .map(|span| span.token().text().to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(hidden(&snapshot), ["~~~~js", "~~~~"]);
        assert!(snapshot.tokens().iter().any(|span| {
            span.token().id().as_ref() == "code-toolbar"
                && span.token().text().as_ref() == concat!("```", "rust")
        }));
        assert_eq!(
            preview.code_blocks[1].toolbar.as_ref().unwrap().code,
            "last line"
        );
        let block = &preview.code_blocks[0];
        assert_eq!(&source[block.preview_range(&(0..0))], "> const a = 1;\r\n");
        let cursor = source.find("const").unwrap();
        assert_eq!(block.preview_range(&(cursor..cursor)), block.source);
        let snapshot = content(&mut preview, cursor..cursor);
        assert!(hidden(&snapshot).is_empty());
        assert_eq!(&source[preview.code_blocks[1].body.clone()], "last line");
    }

    #[test]
    fn paragraph_edit_shifts_later_ranges_without_reparsing_them() {
        let source = "Edit **bold** here\n\n# Later\n\n```rs\nfn main() {}\n```";
        let mut preview = parse(source);
        let at = source.find("bold").unwrap() + 1;
        let mut updated = source.to_owned();
        updated.insert_str(at, "好");
        let edit = InputEdit {
            start_byte: at,
            old_end_byte: at,
            new_end_byte: at + "好".len(),
            start_position: Point::new(0, at),
            old_end_position: Point::new(0, at),
            new_end_position: Point::new(0, at + "好".len()),
        };
        assert!(preview.reparse_paragraph(&updated, edit));
        preview.source = updated.clone().into();
        let mut full = parse(&updated);
        assert_eq!(content(&mut preview, 0..0), content(&mut full, 0..0));
        assert_eq!(preview.code_blocks[0].body, full.code_blocks[0].body);
    }

    #[test]
    fn diagrams_and_formulas_switch_as_blocks() {
        let source = "Before\n\n$$\n\\frac{a}{b}\n$$\n\n~~~mermaid\nflowchart LR\nA-->B\n~~~";
        let mut preview = parse(source);
        let snapshot = content(&mut preview, 0..0);
        assert_eq!(snapshot.text().as_ref(), source);
        assert_eq!(
            markers(&snapshot),
            [
                "$$",
                "\\frac{a}{b}",
                "$$",
                "~~~mermaid",
                "flowchart LR",
                "A-->B",
                "~~~"
            ]
        );
        assert_eq!(
            preview
                .blocks
                .elements
                .iter()
                .filter(|element| element.graphic.is_some())
                .count(),
            2
        );

        let math = source.find("frac").unwrap();
        let snapshot = content(&mut preview, math..math);
        assert_eq!(
            markers(&snapshot),
            ["~~~mermaid", "flowchart LR", "A-->B", "~~~"]
        );
        let diagram = source.find("A-->B").unwrap();
        let snapshot = content(&mut preview, diagram..diagram);
        assert_eq!(markers(&snapshot), ["$$", "\\frac{a}{b}", "$$"]);
    }

    #[test]
    fn distant_viewport_only_collects_nearby_markers() {
        let line = "**bold** and *italic*\n\n";
        let source = line.repeat(5_000);
        let preview = parse(&source);
        let start = 4_900 * line.len();
        let viewport = start..start + 5 * line.len();
        let markers = preview.replacements_in_viewport(&viewport);
        assert_eq!(markers.len(), 20);
        assert!(projection::needs_background(&markers));
    }

    #[test]
    fn go_fences_distinguish_keywords_calls_types_literals_and_comments() {
        use crate::workspace::theme::{markdown_code_theme, register_code_highlighting};

        register_code_highlighting();
        let source = "Notes\n\n~~~go\nfunc Work[T any](mu Lockable) T {\n\tmu.Lock() // 注释\n\tif true { return nil }\n\tprintln(\"green\", 0)  // already spaced\n}\n~~~";
        let mut preview = parse(source);
        preview.update_code_highlighter(&Rope::from(source), None);
        for dark in [false, true] {
            let theme = markdown_code_theme(dark);
            let styles = preview.code_styles(&(0..source.len()), &theme);
            for (literal, group) in [
                ("func", "keyword"),
                ("Work", "function"),
                ("Lock()", "function"),
                ("[", "type"),
                ("T any", "type"),
                ("Lockable", "type"),
                ("\"green\"", "string"),
                ("0", "number"),
                ("nil", "number"),
                ("true", "number"),
                ("// 注释", "comment"),
            ] {
                let start = source.find(literal).unwrap();
                let decoration = styles
                    .iter()
                    .find(|entry| entry.range.contains(&start))
                    .unwrap_or_else(|| panic!("missing style for {literal}: {styles:?}"));
                assert_eq!(
                    decoration.style.color,
                    theme.style(group).unwrap().color,
                    "{literal}"
                );
                assert!(decoration.style.font_style.is_none(), "{literal}");
            }
        }
        let gap = comment_gap(source, source.find("// 注释").unwrap()).unwrap();
        assert_eq!(gap.label.as_ref(), "comment-gap-1");
        assert_eq!(&source[gap.range], "//");
        assert!(comment_gap(source, source.find("// already spaced").unwrap()).is_none());
        assert_eq!(
            comment_gap("call()// comment", 6).unwrap().label.as_ref(),
            "comment-gap-2"
        );
        assert!(comment_gap("\t// comment", 1).is_none());
    }

    #[test]
    fn live_code_uses_language_colors_at_source_offsets_in_both_themes() {
        let source = "# Heading\n\n```rs\nfn main() { let a = \"你好\"; }\n```\n\n> ```python\n> def greet():\n>     return 42\n> ```";
        let mut preview = parse(source);
        for theme in [
            HighlightTheme::default_light(),
            HighlightTheme::default_dark(),
        ] {
            preview.update_code_highlighter(&Rope::from(source), None);
            let styles = preview.code_styles(&(0..source.len()), &theme);
            for keyword in ["fn", "def", "return"] {
                let start = source.find(keyword).unwrap();
                assert!(
                    styles.iter().any(|decoration| {
                        decoration.range.start <= start
                            && decoration.range.end >= start + keyword.len()
                            && decoration.style.color
                                == theme.style("keyword").and_then(|style| style.color)
                            && decoration.style.color.is_some()
                    }),
                    "{keyword} should have a keyword color: {styles:?}"
                );
            }
            assert!(
                styles
                    .iter()
                    .all(|decoration| decoration.range.start >= source.find("fn").unwrap())
            );
        }
    }
}
