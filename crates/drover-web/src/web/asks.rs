use super::{App, BTreeMap, Icon, ReducerAction, Tone, api, fmt, icon, now, rich, save, selected};
use drover_client::AskRecord;
use leptos::prelude::*;

pub(super) fn snooze(a: App, change: impl FnOnce(&mut BTreeMap<String, i64>)) {
    a.snoozed.update(|m| {
        change(m);
        save("ask-snooze", &serde_json::to_string(m).unwrap_or_default());
    });
}
fn postpone(a: App, id: &str) {
    let seconds = i64::from(a.snooze_minutes.get_untracked()) * 60;
    let deadline = now().saturating_add(seconds).saturating_mul(1000);
    snooze(a, |m| m.extend([(id.to_owned(), deadline)]));
}
fn answer(a: App, id: String, value: String) {
    if value.trim().is_empty() {
        a.message("Enter a reply first", Tone::Warn);
        return;
    }
    if !a.board.with_untracked(|b| b.open_asks().iter().any(|x| x.id == id)) {
        a.message("This request has already been answered", Tone::Muted);
        return;
    }
    a.action(
        async move {
            let response = api().answer_ask(&id, &value, Some("ui")).await?;
            a.reduce(ReducerAction::AskAnswered(response));
            a.drafts.update(|m| m.retain(|k, _| *k != id));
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
    let thumbnail = |(index, image): (usize, &String)| {
        let all = images.clone();
        view! {<button class="thumbnail" on:click=move|_|a.gallery.set(Some((all.clone(),index)))>
            <img loading="lazy" src=image.clone() alt=format!("Attachment {}",index+1)/>
        </button>}
    };
    images.iter().enumerate().map(thumbnail).collect_view().into_any()
}
fn card(a: App, ask: &AskRecord) -> AnyView {
    let approval = fmt::is_approval_ask(ask);
    let choices = fmt::ask_buttons(ask);
    let draft = move |id: &str| a.drafts.with_untracked(|d| d.get(id).cloned().unwrap_or_default());
    let reply = draft(&ask.id);
    let edit_id = ask.id.clone();
    let later_id = ask.id.clone();
    let expanded = RwSignal::new(!reply.is_empty() || choices.is_empty());
    let question = ask.clone();
    let send = move |_| match fmt::resolve_ask_text_reply(Some(&question), &draft(&question.id)) {
        Ok(Some(text)) => answer(a, question.id.clone(), text),
        Ok(None) => a.message("Write a reply first", Tone::Warn),
        Err(message) => a.message(message, Tone::Warn),
    };
    view!{<article class="ask"><div class="between"><strong class="warn">{icon(Icon::Alert)}" Needs you"</strong>
        <small>{ask.repo.clone()}{ask.issue.map(|n|format!(" #{n}"))}" · "{ask.id.clone()}</small></div>
        {rich::text(a,&ask.question,false)}<div class="thumbnails">{pictures(a,ask)}</div>
        <div class="actions">{choices.into_iter().map(|option|{
            let id=ask.id.clone();
            view!{<button on:click=move|_|answer(a,id.clone(),option.answer.clone())>{option.label}</button>}
        }).collect_view()}
        <button aria-expanded=move||selected(expanded.get()) on:click=move|_|expanded.update(|v|*v= !*v)>{if approval{"Feedback"}else{"Reply"}}</button>
        <button on:click=move|_|postpone(a,&later_id)>{move||format!("Snooze {}m",a.snooze_minutes.get())}</button></div>
        <div hidden=move||!expanded.get()><textarea aria-label="Reply" placeholder=if approval{"Revision feedback"}else{"Your reply"} prop:value=reply on:input=move|event|a.drafts.update(|d|{d.insert(edit_id.clone(),event_target_value(&event));})></textarea>
        <div class="actions"><button class="primary" on:click=send>{if approval{"Request changes"}else{"Answer"}}</button>
        </div></div>
    </article>}.into_any()
}
pub(super) fn banner(a: App) -> impl IntoView {
    let asks = Memo::new(move |_| a.board.with(|b| b.open_asks().into_iter().cloned().collect::<Vec<_>>()));
    let visible = Memo::new(move |_| {
        let until = a.snoozed.get();
        let now = a.clock.get().saturating_mul(1000);
        asks.get()
            .into_iter()
            .filter(|v| until.get(&v.id).is_none_or(|t| *t <= now))
            .collect::<Vec<_>>()
    });
    view! {<For each=move||visible.get() key=|v| (v.id.clone(),v.question.clone(),v.options.clone(),v.images.clone()) children=move|v|card(a,&v)/>
        {move||{
            let later=asks.with(Vec::len).saturating_sub(visible.with(Vec::len));
            (later>0).then(||view!{<button class="warn" on:click=move|_|snooze(a,BTreeMap::clear)>{format!("Show {later} snoozed request{}", if later==1{""}else{"s"})}</button>})
        }}
    }
}
pub(super) fn gallery(a: App) -> impl IntoView {
    move || {
        a.gallery.get().and_then(|(images,index)|{
        let url=images.get(index)?.to_owned();
        let dialog=NodeRef::<leptos::html::Dialog>::new();
        Effect::new(move |_|if let Some(el)=dialog.get(){drop(el.show_modal());});
        Some(view!{<dialog class="lightbox" node_ref=dialog aria-label="Image viewer"
            on:cancel=move|e:web_sys::Event|{e.prevent_default();a.gallery.set(None);}
            on:click=move|e|{if event_target::<web_sys::Element>(&e).tag_name()=="DIALOG"{a.gallery.set(None);}}>
            <img src=url alt="Request attachment"/>
            <div class="actions"><button on:click=move|_|a.switch_image(-1)>"Previous"</button>
            <span>{format!("{} / {}",index+1,images.len())}</span><button on:click=move|_|a.switch_image(1)>"Next"</button>
            <button on:click=move|_|a.gallery.set(None)>"Close image"</button></div>
        </dialog>})
    })
    }
}
