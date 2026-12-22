use super::{App, Icon, clipboard, fmt, icon, link};
use fmt::transcript::{Block, Line, Span, parse};
use leptos::prelude::*;

fn word(s: Span) -> AnyView {
    if let Some(href) = s.link {
        return link(s.text, &href);
    }
    view! {<span class=s.ink>{s.text}</span>}.into_any()
}
fn line(l: Line) -> impl IntoView {
    let blank = l.spans.is_empty();
    view! {<div class=l.kind>{l.spans.into_iter().map(word).collect_view()}{blank.then_some(" ")}</div>}
}
fn block(a: App, b: Block) -> AnyView {
    let text = b.text();
    let (label, long) = b.command();
    let count = b.lines.len();
    let lines = b.lines.into_iter().map(line).collect_view();
    match b.kind {
        "prompt" => view! {<details><summary>{format!("Original request · {count} lines")}</summary>{lines}</details>}
            .into_any(),
        "code" | "diff" => view! {<div class="codeblock"><div class="between">
        <small>{b.label}</small><button on:click=move|_|clipboard(a,&text)>{icon(Icon::Copy)}"Copy"</button>
        </div><div class="source" tabindex="0">{lines}</div></div>}
        .into_any(),
        "tool" => {
            let failed = b.status == "failed";
            let cls = match b.status.as_str() {
                "failed" => "bad",
                "completed" => "good",
                _ => "muted",
            };
            view! {<details open=failed||!long class="tool">
                <summary><code>{label}</code><strong class=cls>{b.status}</strong></summary>
                {long.then_some(view!{<div class="source">{lines}</div>})}
            </details>}
            .into_any()
        }
        "heading" => view! {<h3>{lines}</h3>}.into_any(),
        "bullet" => view! {<div class="bullet">"• "{lines}</div>}.into_any(),
        "quote" => view! {<blockquote>{lines}</blockquote>}.into_any(),
        _ => view! {<div class=b.kind>{lines}</div>}.into_any(),
    }
}
pub(super) fn text(a: App, text: &str, lane: bool) -> AnyView {
    let blocks = parse(text, lane);
    view! {<div class="rich">{blocks.into_iter().map(|b|block(a,b)).collect_view()}</div>}.into_any()
}
pub(super) fn patch(a: App, raw: &str) -> AnyView {
    block(a, fmt::transcript::diff(raw))
}
