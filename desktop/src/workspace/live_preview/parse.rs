use super::graphics::{GraphicKind, MarkdownGraphic};
use super::{CodeBlock, InputEdit, Layer, LivePreview, Mark, PreviewElement, TableRow, shift};
use markdown::mdast::{AlignKind, Node};
use std::{ops::Range, sync::Arc};

impl LivePreview {
    pub(super) fn parse_document(&mut self, source: &str) {
        self.inline = Layer::default();
        self.blocks = Layer::default();
        self.code_blocks.clear();
        self.paragraphs.clear();
        if let Ok(document) = markdown::to_mdast(source, &parse_options())
            && let Some(children) = document.children()
        {
            for child in children {
                if matches!(child, Node::Paragraph(_))
                    && let Some(range) = node_range(child)
                    && !source[range.clone()].contains(['[', '\r', '\n'])
                {
                    self.paragraphs.push(range);
                }
                self.visit(child, source);
            }
        }
        self.inline.index();
        self.blocks.index();
    }

    pub(super) fn reparse_paragraph(&mut self, source: &str, edit: InputEdit) -> bool {
        let old = &self.source;
        let index = self
            .paragraphs
            .partition_point(|range| range.end < edit.start_byte);
        let Some(paragraph) = self.paragraphs.get(index).cloned() else {
            return false;
        };
        let Some(removed) = old.get(edit.start_byte..edit.old_end_byte) else {
            return false;
        };
        let Some(inserted) = source.get(edit.start_byte..edit.new_end_byte) else {
            return false;
        };
        // Reparse isolated one-line paragraphs after ordinary typing. Markdown syntax
        // edits and changes at block boundaries take the full parser path.
        let plain = |fragment: &str| fragment.chars().all(|c| c.is_alphanumeric() || c == ' ');
        if edit.start_byte <= paragraph.start
            || edit.old_end_byte > paragraph.end
            || !plain(removed)
            || !plain(inserted)
        {
            return false;
        }
        let delta = inserted.len() as isize - removed.len() as isize;
        let mut updated = paragraph.clone();
        updated.end = updated.end.checked_add_signed(delta).unwrap();
        let Some(fragment) = source.get(updated.clone()) else {
            return false;
        };
        let Ok(Node::Root(document)) = markdown::to_mdast(fragment, &parse_options()) else {
            return false;
        };
        let [node @ Node::Paragraph(_)] = document.children.as_slice() else {
            return false;
        };
        if node_range(node) != Some(0..fragment.len()) {
            return false;
        }
        let mut parsed = Self::default();
        parsed.visit(node, fragment);
        for layer in [&mut parsed.inline, &mut parsed.blocks] {
            for element in &mut layer.elements {
                element.shift(paragraph.start as isize);
            }
        }

        for (layer, parsed) in [
            (&mut self.inline, parsed.inline),
            (&mut self.blocks, parsed.blocks),
        ] {
            let start = layer
                .elements
                .partition_point(|element| element.source.start < paragraph.start);
            let end = layer
                .elements
                .partition_point(|element| element.source.start < paragraph.end);
            for element in &mut layer.elements[end..] {
                element.shift(delta);
            }
            layer.elements.splice(start..end, parsed.elements);
            layer.index();
        }
        self.paragraphs[index] = updated;
        for range in &mut self.paragraphs[index + 1..] {
            shift(range, delta);
        }
        let first = self
            .code_blocks
            .partition_point(|block| block.source.start < paragraph.end);
        for block in &mut self.code_blocks[first..] {
            shift(&mut block.source, delta);
            shift(&mut block.body, delta);
        }
        true
    }

    fn visit(&mut self, node: &Node, source: &str) {
        if let Some(outer) = node_range(node) {
            let mut element = PreviewElement::new(outer.clone());
            match node {
                Node::Heading(_)
                | Node::Strong(_)
                | Node::Emphasis(_)
                | Node::Delete(_)
                | Node::Link(_)
                | Node::LinkReference(_) => {
                    let mark = match node {
                        Node::Heading(_) | Node::Strong(_) => Mark::Bold,
                        Node::Emphasis(_) => Mark::Italic,
                        Node::Delete(_) => Mark::Strike,
                        _ => Mark::Link,
                    };
                    if let Some(children) = node.children()
                        && let Some(first) = children.first().and_then(node_range)
                        && let Some(last) = children.last().and_then(node_range)
                    {
                        if matches!(node, Node::Heading(_)) {
                            element.source = line_range(source, outer.clone());
                        }
                        element.mark = Some((first.start..last.end, mark));
                        element.replace(outer.start..first.start, "hide", source);
                        // Setext underlines and long link destinations can continue on another line.
                        let mut start = last.end;
                        for part in source[last.end..outer.end].split_inclusive('\n') {
                            let end = start + part.trim_end_matches(['\r', '\n']).len();
                            element.replace(start..end, "hide", source);
                            start += part.len();
                        }
                    }
                }
                Node::InlineCode(_) => {
                    let raw = &source[outer.clone()];
                    let ticks = raw.bytes().take_while(|byte| *byte == b'`').count();
                    let inner = &raw[ticks..raw.len() - ticks];
                    let padding = usize::from(
                        inner.starts_with(' ')
                            && inner.ends_with(' ')
                            && !inner.trim_matches(' ').is_empty(),
                    );
                    let start = outer.start + ticks + padding;
                    let end = outer.end - ticks - padding;
                    element.mark = Some((start..end, Mark::Code));
                    element.replace(outer.start..start, "hide", source);
                    element.replace(end..outer.end, "hide", source);
                }
                Node::Math(math) => {
                    self.graphic(element, GraphicKind::Math, &math.value, source);
                    return;
                }
                Node::InlineMath(math) => {
                    self.graphic(element, GraphicKind::Math, &math.value, source);
                    return;
                }
                Node::Code(code) => {
                    if code
                        .lang
                        .as_deref()
                        .is_some_and(|lang| lang.eq_ignore_ascii_case("mermaid"))
                        && self.graphic(
                            PreviewElement::new(outer.clone()),
                            GraphicKind::Mermaid,
                            &code.value,
                            source,
                        )
                    {
                        return;
                    }
                    let block = CodeBlock::new(outer, code, source);
                    for (index, range) in block.fences.iter().enumerate() {
                        let label = if index == 0 && block.toolbar.is_some() {
                            "code-toolbar"
                        } else {
                            "hide"
                        };
                        element.replace(range.clone(), label, source);
                    }
                    self.blocks.elements.push(element);
                    self.code_blocks.push(block);
                    return;
                }
                Node::Image(image) => {
                    element.replace(outer, format!("image:{}", image.url), source);
                    self.blocks.elements.push(element);
                    return;
                }
                Node::Table(table) => {
                    let alignment: Arc<[AlignKind]> = table.align.clone().into();
                    for (index, row) in table.children.iter().enumerate() {
                        let Some(range) = node_range(row) else {
                            continue;
                        };
                        let Some(children) = row.children() else {
                            continue;
                        };
                        let cells = (0..alignment.len())
                            .map(|column| {
                                children
                                    .get(column)
                                    .map_or_else(String::new, Node::to_string)
                                    .into()
                            })
                            .collect();
                        let count = element.replacements.len();
                        element.replace(range, "table", source);
                        if let Some(replacement) = element.replacements.get_mut(count) {
                            replacement.row = Some(TableRow {
                                cells,
                                alignment: alignment.clone(),
                                header: index == 0,
                            });
                        }
                    }
                    if let Some(header) = table.children.first().and_then(node_range) {
                        let start = source[header.end..element.source.end]
                            .find('\n')
                            .map(|newline| header.end + newline + 1);
                        if let Some(start) = start {
                            let end = source[start..element.source.end]
                                .find('\n')
                                .map_or(element.source.end, |newline| start + newline);
                            // Leave quote/list prefixes to their own line decorations.
                            let raw = &source[start..end];
                            if let Some(first) = raw.find(['|', '-', ':']) {
                                let finish = start + raw.trim_end().len();
                                element.replace(start + first..finish, "hide", source);
                            }
                        }
                    }
                    element
                        .replacements
                        .sort_by_key(|marker| marker.range.start);
                    self.blocks.elements.push(element);
                    // When expanded the table is edited as a single source block.
                    return;
                }
                Node::Blockquote(_) => {
                    self.quote_lines(outer, source);
                }
                Node::ListItem(item) => {
                    let start = outer.start;
                    let line_end = source[start..]
                        .find('\n')
                        .map_or(source.len(), |at| start + at);
                    element.source = line_range(source, start..line_end);
                    let raw = &source[start..line_end];
                    if let Some(checked) = item.checked
                        && let Some(at) = raw.find(']')
                        && let Some(marker) = raw.get(..=at)
                        && marker.contains('[')
                    {
                        element.replace(
                            start..start + marker.len(),
                            if checked { "☑" } else { "☐" },
                            source,
                        );
                    } else if raw.starts_with(['-', '+', '*']) {
                        element.replace(start..start + 1, "•", source);
                    }
                }
                Node::ThematicBreak(_) => {
                    element.source = line_range(source, outer.clone());
                    element.replace(outer, "rule", source);
                }
                Node::Text(_) => self.highlights(outer, source),
                _ => {}
            }
            if element.mark.is_some() || !element.replacements.is_empty() {
                self.inline.elements.push(element);
            }
        }
        if let Some(children) = node.children() {
            for child in children {
                self.visit(child, source);
            }
        }
    }

    fn graphic(
        &mut self,
        mut element: PreviewElement,
        kind: GraphicKind,
        content: &str,
        source: &str,
    ) -> bool {
        let line = line_range(source, element.source.clone());
        // A block graphic needs the full available width. Keep nested and inline
        // occurrences editable in the ordinary text layout.
        if !source[line.start..element.source.start].trim().is_empty()
            || !source[element.source.end..line.end].trim().is_empty()
            || !kind.accepts(content)
        {
            return false;
        }
        let mut start = element.source.start;
        for part in source[element.source.clone()].split_inclusive('\n') {
            let row = part.trim_end_matches(['\r', '\n']);
            if !row.is_empty() {
                let count = element.replacements.len();
                element.replace(start..start + row.len(), "graphic", source);
                // A row rejected by atomic-token validation must remain outside the overlay.
                if element.replacements.len() == count {
                    return false;
                }
            }
            start += part.len();
        }
        element.graphic = Some(Arc::new(MarkdownGraphic {
            kind,
            markup: content.to_owned().into(),
        }));
        self.blocks.elements.push(element);
        true
    }

    fn quote_lines(&mut self, outer: Range<usize>, source: &str) {
        let mut start = outer.start;
        for raw in source[outer].split_inclusive('\n') {
            let end = start + raw.trim_end_matches(['\r', '\n']).len();
            let mut element = PreviewElement::new(line_range(source, start..end));
            let trimmed = raw.trim_start_matches([' ', '\t']);
            if trimmed.starts_with('>') {
                let marker = start + raw.len() - trimmed.len();
                element.replace(marker..marker + 1, "│", source);
            }
            element.mark = Some((start..end, Mark::Quote));
            self.inline.elements.push(element);
            start += raw.len();
        }
    }

    fn highlights(&mut self, outer: Range<usize>, source: &str) {
        let mut open = None;
        for (at, _) in source[outer.clone()].match_indices("==") {
            let at = outer.start + at;
            let slashes = source[..at]
                .bytes()
                .rev()
                .take_while(|byte| *byte == b'\\')
                .count();
            if slashes % 2 != 0
                || source.as_bytes().get(at + 2) == Some(&b'=')
                || at
                    .checked_sub(1)
                    .and_then(|before| source.as_bytes().get(before))
                    == Some(&b'=')
            {
                continue;
            }
            if let Some(start) = open.take()
                && let inner = &source[start + 2..at]
                && !inner.trim().is_empty()
                && !inner.contains(['\r', '\n'])
            {
                let mut element = PreviewElement::new(start..at + 2);
                element.mark = Some((start + 2..at, Mark::Highlight));
                element.replace(start..start + 2, "hide", source);
                element.replace(at..at + 2, "hide", source);
                self.inline.elements.push(element);
            } else {
                open = Some(at);
            }
        }
    }
}

fn parse_options() -> markdown::ParseOptions {
    let mut options = markdown::ParseOptions::gfm();
    options.constructs.math_flow = true;
    options.constructs.math_text = true;
    options.math_text_single_dollar = false;
    options
}

fn line_range(source: &str, range: Range<usize>) -> Range<usize> {
    source[..range.start].rfind('\n').map_or(0, |at| at + 1)
        ..source[range.end..]
            .find('\n')
            .map_or(source.len(), |at| range.end + at)
}

fn node_range(node: &Node) -> Option<Range<usize>> {
    let position = node.position()?;
    Some(position.start.offset..position.end.offset)
}
