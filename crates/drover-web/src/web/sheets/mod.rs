use super::{
    App, Sheet, asks, backlog, events, filter, fmt, html, issue, lanes, ops, pets_page, queue, repos, settings, toast,
};
use drover_presentation::pet_settings as words;
use leptos::prelude::*;

fn body(a: App, route: Sheet) -> (String, AnyView) {
    match route {
        Sheet::Repos => ("Repositories".into(), repos::page(a)),
        Sheet::View => ("View options".into(), queue::options(a)),
        Sheet::Settings => ("Settings".to_owned(), settings::page(a)),
        Sheet::Pets => (words::TITLE.to_owned(), pets_page::page(a)),
        Sheet::AddPet => (words::ADD.to_owned(), pets_page::adding(a)),
        Sheet::Setup => ("Setup and readiness".to_owned(), {
            let query = RwSignal::new(String::new());
            view! {{filter(query,"Filter gaps")}{move||a.read(|s|ops::setup(a,s,&query.get()))}}.into_any()
        }),
        Sheet::Limits => (
            "Fleet status".to_owned(),
            view! {{queue::summary(a)}{ops::limits_strip(a)}{move||a.read(|s|ops::limits(a,s))}}.into_any(),
        ),
        Sheet::NewIssue => ("New issue".to_owned(), backlog::new_issue(a)),
        Sheet::Backlog => ("Backlog".to_owned(), backlog::page(a)),
        Sheet::Issue(repo, n) => (fmt::queue_key(&repo, n), issue::detail(a, repo, n)),
        Sheet::Event(seq) => (format!("Event #{seq}"), events::detail(a, seq)),
        Sheet::Lane(name) => ("Lane".to_owned(), lanes::detail(a, &name)),
        Sheet::Requests => ("Needs you".into(), asks::banner(a).into_any()),
        Sheet::Jobs => ("Jobs".into(), ops::page(a).into_any()),
        Sheet::Job(repo, job) => (
            job.clone(),
            (move || a.read(|s| ops::detail(a, s, &repo, &job))).into_any(),
        ),
    }
}
pub(super) fn container(a: App) -> impl IntoView {
    move || {
        a.sheets.with(|open|open.last().cloned()).map(|route|{
        let previous=html(document().active_element());
        let dialog=NodeRef::<leptos::html::Dialog>::new();
        let is_lane=matches!(route,Sheet::Lane(_));
        let (title,content)=untrack(||body(a,route));
        let show_back=a.sheets.with_untracked(|open|open.len()>1);
        let outside=StoredValue::new(false);
        Effect::new(move |_|if let Some(el)=dialog.get(){drop(el.show_modal());});
        let saved=StoredValue::new_local(previous);
        on_cleanup(move||{
            if let Some(Some(el))=saved.try_get_value(){drop(el.focus());}
        });
        view!{<dialog node_ref=dialog class:lane-dialog=is_lane aria-labelledby="sheet-title"
            on:cancel=move|e:web_sys::Event|{e.prevent_default();a.dismiss();}
            on:pointerdown=move|e|outside.set_value(event_target::<web_sys::Element>(&e).tag_name()=="DIALOG")
            on:click=move|e|{if outside.get_value() && event_target::<web_sys::Element>(&e).tag_name()=="DIALOG"{a.dismiss();}}>
            <div class="sheet"><div class="sheet-heading">
            {show_back.then(||view!{<button on:click=move|_|a.dismiss()>"‹ Back"</button>})}
            <h2 id="sheet-title">{title}</h2><button on:click=move|_|a.dismiss()>"Close"</button></div>
            {move||(!a.error.with(String::is_empty)).then(||view!{<div role="alert" class="bad">{a.error.get()}</div>})}
            {content}
            {toast(a)}
            </div>
        </dialog>}
    })
    }
}
