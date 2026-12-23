use super::{App, BTreeMap, Icon, ReducerAction, api, fmt, icon, now, rich, save, selected};
use drover_client::AskRecord;
use fmt::ApprovalVerb;
use leptos::prelude::*;

fn snooze(a: App, id: &str) {
    let deadline = now()
        .saturating_add(i64::from(a.options().snooze_minutes.get_untracked()) * 60)
        .saturating_mul(1000);
    a.options().snoozed.update(|m| {
        m.insert(id.to_owned(), deadline);
        save("ask-snooze", &serde_json::to_string(m).unwrap_or_default());
    });
}
fn answer(a: App, id: String, value: String) {
    if value.trim().is_empty() {
        a.message("Enter a reply first");
        return;
    }
    if !a.board.with_untracked(|b| b.open_asks().iter().any(|x| x.id == id)) {
        a.message("This request has already been answered");
        return;
    }
    a.action(
        async move {
            let response = api().answer_ask(&id, &value, Some("ui")).await?;
            a.board.update(|b| {
                b.reduce(ReducerAction::AskAnswered(response));
            });
            a.options().drafts.update(|m| {
                m.remove(&id);
            });
            Ok(())
        },
        "Answer recorded",
        false,
    );
}
fn pictures(a: App, ask: &AskRecord) -> AnyView {
    let images = ask
        .images
        .iter()
        .filter_map(|name| drover_client::client::ask_image_path(&ask.id, name))
        .map(|path| format!("/api/v1{path}"))
        .collect::<Vec<_>>();
    images
        .iter()
        .enumerate()
        .map(|(index, image)| {
            let all = images.clone();
            view! {<button class="thumbnail" on:click=move|_|a.options().gallery.set(Some((all.clone(),index)))>
                <img loading="lazy" src=image.clone() alt=format!("Attachment {}",index+1)/>
            </button>}
        })
        .collect_view()
        .into_any()
}
fn card(a: App, ask: &AskRecord) -> AnyView {
    let approval = fmt::is_approval_ask(ask);
    let id = ask.id.clone();
    let choices = if approval {
        fmt::approval_extra_options(&ask.options)
    } else {
        fmt::ask_option_picks(&ask.options)
    };
    let reply = a
        .options()
        .drafts
        .with_untracked(|d| d.get(&id).cloned().unwrap_or_default());
    let edit_id = id.clone();
    let later_id = id.clone();
    let question = (*ask).clone();
    let send = move |_| {
        let input = a
            .options()
            .drafts
            .with_untracked(|d| d.get(&id).cloned().unwrap_or_default());
        match fmt::resolve_ask_text_reply(Some(&question), &input) {
            Ok(Some(text)) => answer(a, id.clone(), text),
            Ok(None) => a.message("Write a reply first"),
            Err(message) => a.message(message),
        }
    };
    let expanded = RwSignal::new(!reply.is_empty() || choices.is_empty() && !approval);
    let verbs = approval.then(|| {
        [ApprovalVerb::Approve, ApprovalVerb::Park]
            .into_iter()
            .map(|verb| {
                let id = ask.id.clone();
                let label = fmt::approval_verb_label(&ask.options, verb);
                let choice = fmt::approval_choice(&ask.options, verb, "").unwrap_or_default();
                view! {<button on:click=move|_|answer(a,id.clone(),choice.clone())>{label}</button>}
            })
            .collect_view()
    });
    view!{<article class="ask"><div class="between"><strong class="warn">{icon(Icon::Alert)}" Needs you"</strong>
        <small>{ask.repo.clone()}{ask.issue.map(|n|format!(" #{n}"))}" · "{ask.id.clone()}</small></div>
        {rich::text(a,&ask.question,false)}<div class="thumbnails">{pictures(a,ask)}</div>
        <div class="actions">{verbs}{choices.into_iter().map(|option|{
            let id=ask.id.clone();
            view!{<button on:click=move|_|answer(a,id.clone(),option.answer.clone())>{option.label}</button>}
        }).collect_view()}
        <button aria-expanded=move||selected(expanded.get()) on:click=move|_|expanded.update(|v|*v= !*v)>{if approval{"Feedback"}else{"Reply"}}</button>
        <button on:click=move|_|snooze(a,&later_id)>{move||format!("Snooze {}m",a.options().snooze_minutes.get())}</button></div>
        <div hidden=move||!expanded.get()><textarea aria-label="Reply" placeholder=if approval{"Revision feedback"}else{"Your reply"} prop:value=reply on:input=move|event|a.options().drafts.update(|d|{d.insert(edit_id.clone(),event_target_value(&event));})></textarea>
        <div class="actions"><button class="primary" on:click=send>{if approval{"Request changes"}else{"Answer"}}</button>
        </div></div>
    </article>}.into_any()
}
pub(super) fn banner(a: App) -> impl IntoView {
    let asks = Memo::new(move |_| a.board.with(|b| b.open_asks().into_iter().cloned().collect::<Vec<_>>()));
    let visible = Memo::new(move |_| {
        let until = a.options().snoozed.get();
        let now = a.clock.get().saturating_mul(1000);
        asks.get()
            .into_iter()
            .filter(|v| until.get(&v.id).is_none_or(|t| *t <= now))
            .collect::<Vec<_>>()
    });
    view! {<For each=move||visible.get() key=|v| (v.id.clone(),v.question.clone(),v.options.clone(),v.images.clone()) children=move|v|card(a,&v)/>
        {move||{
            let later=asks.with(Vec::len).saturating_sub(visible.with(Vec::len));
            (later>0).then(||view!{<button class="warn" on:click=move|_|{a.options().snoozed.set(BTreeMap::new());save("ask-snooze","{}");}>{format!("Show {later} snoozed request{}", if later==1{""}else{"s"})}</button>})
        }}
    }
}
pub(super) fn gallery(a: App) -> impl IntoView {
    move || {
        a.options().gallery.get().and_then(|(images,index)|{
        let url=images.get(index)?.to_owned();
        let dialog=NodeRef::<leptos::html::Dialog>::new();
        Effect::new(move |_|if let Some(el)=dialog.get(){drop(el.show_modal());});
        Some(view!{<dialog class="lightbox" node_ref=dialog aria-label="Image viewer"
            on:cancel=move|e:web_sys::Event|{e.prevent_default();a.options().gallery.set(None);}
            on:click=move|e|{if event_target::<web_sys::Element>(&e).tag_name()=="DIALOG"{a.options().gallery.set(None);}}>
            <img src=url alt="Request attachment"/>
            <div class="actions"><button on:click=move|_|a.switch_image(-1)>"Previous"</button>
            <span>{format!("{} / {}",index+1,images.len())}</span><button on:click=move|_|a.switch_image(1)>"Next"</button>
            <button on:click=move|_|a.options().gallery.set(None)>"Close image"</button></div>
        </dialog>})
    })
    }
}
