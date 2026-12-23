use super::{Block, Line, Span, fence, safe_link, span};
use pulldown_cmark::{Alignment, CodeBlockKind, Event, Options, Parser, Tag, TagEnd, TextMergeStream};
use std::mem;

#[derive(Default)]
struct Inline {
    spans: Vec<Span>,
    strong: usize,
    emphasis: usize,
    strike: usize,
    links: Vec<Option<String>>,
    remaining_link_bytes: usize,
}

const OPTIONS: Options = Options::ENABLE_GFM
    .union(Options::ENABLE_TABLES)
    .union(Options::ENABLE_STRIKETHROUGH)
    .union(Options::ENABLE_TASKLISTS)
    .union(Options::ENABLE_FOOTNOTES);

fn url_word(text: &str) -> &str {
    let end = text.find(|c: char| matches!(c, '<' | '`') || c.is_whitespace());
    let word = text.split_at(end.unwrap_or(text.len())).0;
    word.split_once("[^").map_or(word, |(url, _)| url)
}

fn escape_url(url: &str, out: &mut String) {
    let mut chars = url.chars();
    while let Some(c) = chars.next() {
        if matches!(c, '*' | '_' | '~' | '[' | ']') {
            out.push('\\');
        }
        out.push(c);
        if c == '\\' {
            out.extend(chars.next());
        }
    }
}

fn protect_urls(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let (mut copied, mut at, mut opaque, mut limit) = (0, 0, 0_usize, raw.len());
    for (event, range) in Parser::new_ext(raw, OPTIONS).into_offset_iter() {
        match event {
            Event::Start(Tag::Link { .. } | Tag::Image { .. } | Tag::CodeBlock(_)) => opaque += 1,
            Event::End(TagEnd::Link | TagEnd::Image | TagEnd::CodeBlock) => opaque -= 1,
            Event::Start(Tag::TableCell) => limit = range.end,
            Event::End(TagEnd::TableCell) => limit = raw.len(),
            Event::Text(_) if opaque == 0 => {
                at = at.max(range.start);
                while let Some(found) = raw.get(at..range.end).and_then(|text| text.find("http")) {
                    let start = at + found;
                    let word = url_word(raw.get(start..limit).unwrap_or_default());
                    let url = bare_url(word);
                    if url.starts_with("https://") || url.starts_with("http://") {
                        out.push_str(raw.get(copied..start).unwrap_or_default());
                        escape_url(url, &mut out);
                        copied = start + url.len();
                    }
                    at = start + word.len().max(4);
                }
            }
            _ => {}
        }
    }
    out.push_str(raw.get(copied..).unwrap_or_default());
    out
}

fn bare_url(word: &str) -> &str {
    let excess = |open: char, close: char| word.matches(close).count().saturating_sub(word.matches(open).count());
    let (mut parens, mut brackets) = (excess('(', ')'), excess('[', ']'));
    word.trim_end_matches(|c: char| match c {
        ')' if parens > 0 => {
            parens -= 1;
            true
        }
        ']' if brackets > 0 => {
            brackets -= 1;
            true
        }
        _ => ".,:;!?>\"'*_~".contains(c),
    })
}

impl Inline {
    fn inherited_link(&mut self) -> Option<String> {
        let url = self.links.last()?.as_ref()?;
        self.remaining_link_bytes = self.remaining_link_bytes.checked_sub(url.len())?;
        Some(url.clone())
    }

    fn push(&mut self, text: &str, ink: &'static str, destination: Option<String>) {
        if !text.is_empty() {
            let href = destination.or_else(|| self.inherited_link());
            self.spans.push(Span {
                strong: self.strong > 0,
                emphasis: self.emphasis > 0,
                strike: self.strike > 0,
                link: href,
                ..span(text, ink)
            });
        }
    }

    fn prose(&mut self, mut text: &str) {
        if self.links.is_empty() {
            while let Some(start) = text.find("http") {
                let (before, suffix) = text.split_at(start);
                let word = url_word(suffix);
                let rest = suffix.split_at(word.len()).1;
                let url = bare_url(word);
                self.push(before, "plain", None);
                self.push(url, "plain", safe_link(url));
                self.push(word.split_at(url.len()).1, "plain", None);
                text = rest;
            }
        }
        self.push(text, "plain", None);
    }

    fn line(&mut self, kind: &'static str) -> Line {
        Line {
            kind,
            spans: mem::take(&mut self.spans),
        }
    }

    fn consume(&mut self, event: Event<'_>) {
        match event {
            Event::Start(Tag::Strong) => self.strong += 1,
            Event::Start(Tag::Emphasis) => self.emphasis += 1,
            Event::Start(Tag::Strikethrough) => self.strike += 1,
            Event::End(TagEnd::Strong) => self.strong -= 1,
            Event::End(TagEnd::Emphasis) => self.emphasis -= 1,
            Event::End(TagEnd::Strikethrough) => self.strike -= 1,
            Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }) => {
                self.links.push(
                    (dest_url.len() <= self.remaining_link_bytes)
                        .then(|| safe_link(&dest_url))
                        .flatten(),
                );
            }
            Event::End(TagEnd::Link | TagEnd::Image) => {
                self.links.pop();
            }
            Event::Text(text) => self.prose(&text),
            Event::Code(text) => self.push(&text, "inline", None),
            Event::InlineHtml(text) | Event::Html(text) => self.push(&text, "plain", None),
            Event::SoftBreak | Event::HardBreak => self.push("\n", "plain", None),
            Event::FootnoteReference(key) => self.push(&format!("[{key}]"), "inline", None),
            _ => {}
        }
    }
}

fn table<'a>(cell: &mut Inline, align: &[Alignment], events: &mut impl Iterator<Item = Event<'a>>) -> Block {
    let mut table = Block::new("table", vec![]);
    table.columns = align
        .iter()
        .map(|value| match value {
            Alignment::Center => "center",
            Alignment::Right => "right",
            _ => "left",
        })
        .collect();
    let mut kind = "th";
    for event in events {
        match event {
            Event::End(TagEnd::Table) => break,
            Event::End(TagEnd::TableHead) => kind = "td",
            Event::End(TagEnd::TableCell) => table.lines.push(cell.line(kind)),
            _ => cell.consume(event),
        }
    }
    table
}

fn code<'a>(kind: &CodeBlockKind<'_>, events: &mut impl Iterator<Item = Event<'a>>) -> Block {
    let tag = match kind {
        CodeBlockKind::Fenced(info) => info.split_whitespace().next().unwrap_or_default(),
        CodeBlockKind::Indented => "",
    };
    let mut raw = String::new();
    for event in events {
        match event {
            Event::End(TagEnd::CodeBlock) => break,
            Event::Text(text) => raw.push_str(&text),
            _ => {}
        }
    }
    fence(&raw.lines().collect::<Vec<_>>(), tag)
}

#[derive(Default)]
struct Flow {
    inline: Inline,
    lists: Vec<Option<u64>>,
    quoted: usize,
    heading: String,
    marker: String,
}

impl Flow {
    fn emit(&mut self, mut block: Block, out: &mut Vec<Block>) {
        block.marker = mem::take(&mut self.marker);
        let depth = self.lists.len().saturating_sub(usize::from(!block.marker.is_empty()));
        block.indent = u8::try_from(depth.min(6)).unwrap_or_default();
        block.quoted = u8::try_from(self.quoted.min(4)).unwrap_or_default();
        out.push(block);
    }

    fn flush(&mut self, out: &mut Vec<Block>) {
        if self.inline.spans.is_empty() {
            return;
        }
        let line = self.inline.line("text");
        let text = line.spans.first().map_or("", |s| s.text.trim_start());
        let kind = if !self.heading.is_empty() {
            "heading"
        } else if !self.marker.is_empty() {
            "bullet"
        } else if self.quoted > 0 {
            "quote"
        } else if text.starts_with("FAIL") || text.starts_with("error:") || text.starts_with("Error:") {
            "error"
        } else if text.starts_with("PASS") {
            "success"
        } else {
            "text"
        };
        let mut block = Block::new(kind, vec![line]);
        block.label = mem::take(&mut self.heading);
        self.emit(block, out);
    }

    fn item(&mut self) {
        self.marker = if let Some(Some(next)) = self.lists.last_mut() {
            let n = *next;
            *next = next.saturating_add(1);
            format!("{n}.")
        } else {
            "•".into()
        };
    }
}

const fn is_boundary(event: &Event<'_>) -> bool {
    matches!(
        event,
        Event::Rule
            | Event::Start(
                Tag::Paragraph
                    | Tag::Heading { .. }
                    | Tag::BlockQuote(_)
                    | Tag::CodeBlock(_)
                    | Tag::HtmlBlock
                    | Tag::List(_)
                    | Tag::FootnoteDefinition(_)
                    | Tag::Table(_)
            )
            | Event::End(
                TagEnd::Paragraph
                    | TagEnd::Heading(_)
                    | TagEnd::BlockQuote(_)
                    | TagEnd::HtmlBlock
                    | TagEnd::List(_)
                    | TagEnd::Item
                    | TagEnd::FootnoteDefinition
            )
    )
}

pub(super) fn render(raw: &str, lane: bool, out: &mut Vec<Block>) {
    let source = protect_urls(raw);
    let mut events = TextMergeStream::new(Parser::new_ext(&source, OPTIONS));
    let mut flow = Flow::default();
    flow.inline.remaining_link_bytes = raw.len().saturating_mul(8).max(8192);
    while let Some(event) = events.next() {
        if is_boundary(&event) {
            flow.flush(out);
        }
        match event {
            Event::Start(Tag::Heading { level, .. }) => flow.heading = level.to_string(),
            Event::Start(Tag::BlockQuote(kind)) => {
                flow.quoted += 1;
                if let Some(alert) = kind {
                    flow.inline.push(&format!("{alert:?}"), "inline", None);
                    flow.flush(out);
                }
            }
            Event::Start(Tag::List(start)) => flow.lists.push(start),
            Event::Start(Tag::Item) => flow.item(),
            Event::TaskListMarker(checked) => flow.marker = if checked { "☑" } else { "☐" }.into(),
            Event::Start(Tag::FootnoteDefinition(name)) => flow.marker = format!("[{name}]"),
            Event::Start(Tag::Table(align)) => {
                let block = table(&mut flow.inline, &align, &mut events);
                flow.emit(block, out);
            }
            Event::Start(Tag::CodeBlock(kind)) => flow.emit(code(&kind, &mut events), out),
            Event::Rule => flow.emit(Block::new("rule", vec![]), out),
            Event::End(TagEnd::BlockQuote(_)) => flow.quoted -= 1,
            Event::End(TagEnd::List(_)) => {
                flow.lists.pop();
            }
            Event::End(TagEnd::Item | TagEnd::FootnoteDefinition) => flow.marker.clear(),
            Event::End(TagEnd::Heading(_)) => flow.heading.clear(),
            Event::SoftBreak | Event::HardBreak if lane => flow.flush(out),
            _ => flow.inline.consume(event),
        }
    }
    flow.flush(out);
}
