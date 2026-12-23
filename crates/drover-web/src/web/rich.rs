use super::{App, Icon, clipboard, fmt, icon, link};
use fmt::transcript::{Block, Line, Patch, Span, parse};
use leptos::prelude::*;

fn word(s: Span) -> AnyView {
    let styled = view! {
        <span class=s.ink class:bold=s.strong class:italic=s.emphasis class:strike=s.strike>{s.text}</span>
    };
    if let Some(href) = s.link {
        view! { <a class="link" href=href target="_blank" rel="noopener noreferrer">{styled}</a> }.into_any()
    } else {
        styled.into_any()
    }
}

fn table(b: Block) -> AnyView {
    let cell = |(align, cell): (&&'static str, Line)| {
        let align = *align;
        let words = cell.spans.into_iter().map(word).collect_view();
        if cell.kind == "th" {
            view! { <th scope="col" style:text-align=align>{words}</th> }.into_any()
        } else {
            view! { <td style:text-align=align>{words}</td> }.into_any()
        }
    };
    let count = b.lines.len().checked_div(b.columns.len()).unwrap_or_default();
    let mut lines = b.lines.into_iter();
    let mut row = |_| {
        let cells = b.columns.iter().zip(lines.by_ref()).map(cell).collect_view();
        view! { <tr>{cells}</tr> }
    };
    let rows = (0..count).map(&mut row).collect_view();
    view! {<div class="table-wrap" tabindex="0"><table><tbody>{rows}</tbody></table></div>}.into_any()
}

fn block(a: App, b: Block) -> AnyView {
    let inset = format!(
        "{}em",
        f32::from(b.indent) * 1.1 + f32::from(b.quoted.saturating_sub(1)) * 0.7
    );
    let marker = (!b.marker.is_empty()).then(|| view! {<span class="marker">{b.marker.clone()}</span>});
    let quoted = b.quoted > 0;
    let body = content(a, b);
    let body = if quoted {
        view! {<blockquote>{body}</blockquote>}.into_any()
    } else {
        body
    };
    view! {<div class="prose-block" style:margin-inline-start=inset>{marker}<div class="grow">{body}</div></div>}
        .into_any()
}

fn line(l: Line) -> impl IntoView {
    let blank = l.spans.is_empty();
    view! {<div class=l.kind>{l.spans.into_iter().map(word).collect_view()}{blank.then_some(" ")}</div>}
}
fn source(a: App, heading: AnyView, copy: String, lines: AnyView) -> AnyView {
    view! {<div class="codeblock"><div class="between">
    {heading}<button on:click=move|_|clipboard(a,&copy)>{icon(Icon::Copy)}"Copy"</button>
    </div><div class="source" tabindex="0">{lines}</div></div>}
    .into_any()
}
fn content(a: App, b: Block) -> AnyView {
    if b.kind == "table" {
        return table(b);
    }
    let text = b.text();
    let (label, long) = b.command();
    let count = b.lines.len();
    let lines = b.lines.into_iter().map(line).collect_view();
    match b.kind {
        "prompt" => view! {<details><summary>{format!("Original request · {count} lines")}</summary>{lines}</details>}
            .into_any(),
        "code" | "diff" => source(a, view! {<small>{b.label}</small>}.into_any(), text, lines.into_any()),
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
        "heading" => match b.label.as_str() {
            "h1" => view! {<h2>{lines}</h2>}.into_any(),
            "h2" => view! {<h3>{lines}</h3>}.into_any(),
            _ => view! {<h4>{lines}</h4>}.into_any(),
        },
        "rule" => view! {<hr/>}.into_any(),
        _ => view! {<div class=b.kind>{lines}</div>}.into_any(),
    }
}
pub(super) fn text(a: App, text: &str, lane: bool) -> AnyView {
    let blocks = parse(text, lane);
    view! {<div class="rich">{blocks.into_iter().map(|b|block(a,b)).collect_view()}</div>}.into_any()
}
pub(super) fn patch(a: App, raw: &str, full: &str) -> AnyView {
    let Patch { summary, block } = fmt::transcript::patch(raw);
    let notice = summary.notice().map(|text| {
        let full = (!full.is_empty()).then(|| view! {" · "{link("Open full diff", full)}});
        view! {<small class="warn patch-notice">{text}{full}</small>}
    });
    let heading = view! {<div class="meta"><small class="patch-totals">{summary.totals()}</small>{notice}</div>};
    let lines = block.lines.into_iter().map(line).collect_view();
    source(a, heading.into_any(), raw.to_owned(), lines.into_any())
}
