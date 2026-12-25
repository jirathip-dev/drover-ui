use drover_client::{ClientError, PetList, PetSource, ReducerAction};
use drover_presentation::pet_file::{self, PetFile};
use drover_presentation::pet_settings::{self as words, AgentPet, Offer, PetSettings, ShelfPet};
use drover_presentation::pets::{Act, Picture};
use js_sys::{Array, Uint8Array};
use leptos::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{Blob, HtmlInputElement, Url};

use super::pets::{Motion, motion, portrait};
use super::{App, Sheet, Tone, api, confirm, opens, selected, spawn_local};

const CARD_PET: f32 = 88.0;
const SHELF_PET: f32 = 50.0;

#[derive(Clone)]
pub(super) struct Shown {
    offer: Offer,
    picture: Picture,
    file: Option<PetSource>,
}

pub(super) fn entry(a: App) -> impl IntoView {
    let known = Memo::new(move |_| a.read(|s| s.pets.is_some()));
    move || {
        known.get().then(|| {
            view! {<h3>{words::TITLE}</h3><div class="actions">{opens(a,Sheet::Pets,words::AGENTS_TITLE)}</div>}
        })
    }
}

#[derive(Clone, Copy)]
struct Choice {
    picked: RwSignal<String>,
    card: Memo<Option<AgentPet>>,
    removing: RwSignal<bool>,
}

async fn changed(a: App, reply: impl Future<Output = Result<PetList, ClientError>>) -> Result<(), ClientError> {
    a.reduce(ReducerAction::PetsChanged(reply.await?));
    Ok(())
}

fn card(a: App, motion: Motion, choice: Choice, card: AgentPet, index: u64) -> impl IntoView {
    let AgentPet {
        agent,
        name,
        pet,
        picture,
        act,
    } = card;
    let own = agent.clone();
    let on = move || {
        choice
            .card
            .with(|card| card.as_ref().is_some_and(|card| card.agent == own))
    };
    view! {<button class="agent-pet" aria-pressed=move||selected(on()) on:click=move|_|choice.picked.set(agent.clone())>
    <span class="stage">{portrait(a,motion,picture,(act,true,index*370),CARD_PET)}</span>
    <b>{name}</b><small>{pet}</small></button>}
}

fn tile(a: App, motion: Motion, choice: Choice, pet: ShelfPet) -> impl IntoView {
    let ShelfPet {
        id,
        name,
        picture,
        removable,
    } = pet;
    let removing = choice.removing;
    let on = {
        let id = id.clone();
        move || {
            let has = |card: &AgentPet| card.picture.id == id;
            !removing.get() && choice.card.with(|card| card.as_ref().is_some_and(has))
        }
    };
    let label = {
        let name = name.clone();
        move || removing.get().then(|| format!("Remove {name}"))
    };
    let act = move |_| {
        if removing.get_untracked() {
            remove(a, removing, &id);
        } else if let Some(card) = choice.card.get_untracked()
            && card.picture.id != id
        {
            let pet = id.clone();
            a.action(
                changed(a, async move { api().choose_pet(&card.agent, &pet).await }),
                "Pet chosen",
                false,
            );
        }
    };
    view! {<button class:away=move||removing.get()&&removable aria-label=label aria-pressed=move||selected(on())
    disabled=move||a.request.get()||(removing.get()&&!removable) on:click=act>
    <span class="stage">{portrait(a,motion,picture,(Act::Reviewing,false,0),SHELF_PET)}</span>{name}</button>}
}

fn remove(a: App, removing: RwSignal<bool>, id: &str) {
    let asked = a
        .read_untracked(PetSettings::new)
        .and_then(|settings| settings.removal(id));
    let Some(asked) = asked else { return };
    if confirm(&format!("{}\n\n{}", asked.question, asked.detail)) {
        removing.set(false);
        let pet = id.to_owned();
        a.action(
            changed(a, async move { api().remove_pet(&pet).await }),
            "Pet removed",
            false,
        );
    }
}

pub(super) fn page(a: App) -> AnyView {
    let motion = motion(a);
    let settings = Memo::new(move |_| a.read(PetSettings::new));
    let picked = RwSignal::new(String::new());
    let removing = RwSignal::new(false);
    let current = move |_: Option<&_>| settings.with(|settings| settings.as_ref()?.agent(&picked.get()).cloned());
    let choice = Choice {
        picked,
        card: Memo::new(current),
        removing,
    };
    let cards = move || {
        let agents = settings.get().map_or_default(|settings| settings.agents);
        let cards = (0..)
            .zip(agents)
            .map(|(index, agent)| card(a, motion, choice, agent, index));
        cards.collect_view()
    };
    let shelf = Memo::new(move |_| settings.get().map_or_default(|settings| settings.shelf));
    let tiles = move || {
        let pets = shelf.get().into_iter();
        pets.map(|pet| tile(a, motion, choice, pet)).collect_view()
    };
    let any = move || shelf.with(|shelf| shelf.iter().any(|pet| pet.removable));
    view! {
        <h3>{words::AGENTS_TITLE}</h3>
        <div class="agent-pets">{cards}</div>
        <h3>{words::SHELF_TITLE}</h3>
        <div class="shelf">{tiles}
            <button class="add-pet" disabled=move||removing.get() on:click=move|_|a.show(Sheet::AddPet)><i aria-hidden="true">"+"</i>{words::ADD}</button></div>
        <p class="muted">{words::MADE_BY_OTHERS}</p>
        {move||any().then(||view!{<div class="actions"><button aria-pressed=move||selected(removing.get())
            on:click=move|_|removing.set(!removing.get_untracked())>{words::REMOVE}</button>
            {move||removing.get().then_some(words::REMOVE_HINT)}</div>})}
    }
    .into_any()
}

fn send(a: App, source: PetSource) {
    let known = a.read_untracked(|s| s.pets.as_ref().map_or_default(|list| list.pets.clone()));
    let reply = async move {
        let reply = api().add_pet(source, &known).await;
        if reply.is_err() {
            a.refresh();
        }
        reply
    };
    a.run(reply, move |pet| {
        if let Some(Shown { file: Some(_), .. }) = a.shown.get_untracked() {
            a.reduce(ReducerAction::PetAdded(pet));
            joined(a);
        } else {
            let offer = Offer {
                id: pet.id.clone(),
                name: pet.name.clone(),
                in_drover: true,
            };
            let picture = drover_presentation::pets::served(&pet);
            a.shown.set(Some(Shown {
                offer,
                picture,
                file: None,
            }));
        }
    });
}

fn joined(a: App) {
    clear(a);
    a.message("Pet added", Tone::Ok);
    a.back();
    a.refresh();
}

fn picture_url(picture: &[u8]) -> Option<String> {
    let parts = Array::of1(&Uint8Array::from(picture));
    Url::create_object_url_with_blob(&Blob::new_with_u8_array_sequence(&parts).ok()?).ok()
}

fn clear(a: App) -> Option<Shown> {
    let shown = a.shown.try_update(Option::take).flatten()?;
    if shown.file.is_some()
        && let Some(url) = &shown.picture.sheet
    {
        a.pets.forget(url);
        drop(Url::revoke_object_url(url));
    }
    Some(shown)
}

pub(super) fn leave(a: App) {
    let Some(Shown { offer, file: None, .. }) = clear(a) else {
        return;
    };
    spawn_local(async move {
        if let Err(error) = changed(a, api().remove_pet(&offer.id)).await {
            a.message(&format!("{} is still in Drover: {error}", offer.name), Tone::Bad);
        }
        a.refresh();
    });
}

fn open(a: App, input: &HtmlInputElement) {
    let Some(file) = input.files().and_then(|files| files.get(0)) else {
        return;
    };
    let session = a.session.get_untracked();
    let bytes = file.array_buffer();
    let size = file.size();
    input.set_value("");
    a.error.set(String::new());
    if size > f64::from(u32::try_from(pet_file::MAX_BYTES).unwrap_or(u32::MAX)) {
        a.error.set(words::TOO_LARGE.into());
        return;
    }
    spawn_local(async move {
        let read = JsFuture::from(bytes).await;
        if a.session.get_untracked() != session {
            return;
        }
        let Ok(buffer) = read else {
            a.error.set("The file cannot be read.".into());
            return;
        };
        let zip = Uint8Array::new(&buffer).to_vec();
        let Some(PetFile { id, name, picture }) = pet_file::read(&zip) else {
            send(a, PetSource::File { id: None, zip });
            return;
        };
        let picture = Picture {
            id: id.clone(),
            sheet: picture_url(&picture),
        };
        let file = PetSource::File {
            id: Some(id.clone()),
            zip,
        };
        clear(a);
        a.shown.set(Some(Shown {
            offer: Offer {
                id,
                name,
                in_drover: false,
            },
            picture,
            file: Some(file),
        }));
    });
}

fn offered(a: App, motion: Motion, shown: Shown) -> AnyView {
    let Shown { offer, picture, file } = shown;
    let words = offer.text();
    let Offer { id, name, in_drover } = offer;
    let accept = move |_| match file.clone() {
        Some(file) => send(a, file),
        None => joined(a),
    };
    let refuse = move |_| {
        if in_drover {
            let id = id.clone();
            let reply = changed(a, async move { api().remove_pet(&id).await });
            a.run(reply, move |()| {
                clear(a);
            });
        } else {
            clear(a);
        }
    };
    view! {<div class="offered"><span class="stage">{portrait(a,motion,picture,(Act::Working,true,0),CARD_PET)}</span>
    <b>{name}</b><p>{words.detail}</p>
    <div class="actions"><button class="primary" disabled=move||a.request.get() on:click=accept>{words.accept}</button>
    <button disabled=move||a.request.get() on:click=refuse>{words.refuse}</button></div></div>}
    .into_any()
}

pub(super) fn adding(a: App) -> AnyView {
    let motion = motion(a);
    let link = RwSignal::new(String::new());
    let picker = NodeRef::<leptos::html::Input>::new();
    let empty = move || link.with(|link| link.trim().is_empty());
    Effect::new(move |_| a.dirty.set(a.shown.with(Option::is_some) || !empty()));
    on_cleanup(move || a.dirty.set(false));
    let ask = move || {
        view! {<form on:submit=move|e|{e.prevent_default();if !empty(){send(a,PetSource::Link(link.get_untracked()));}}>
        <fieldset disabled=move||a.request.get()>
        <label>"Link"<input type="url" inputmode="url" autocomplete="off" placeholder="https://" prop:value=move||link.get()
            on:input=move|e|link.set(event_target_value(&e))/></label>
        <p class="muted">{words::ADD_HINT}</p>
        <div class="actions"><button class="primary" type="submit" disabled=move||a.request.get()||empty()>"Get the pet"</button>
        <button type="button" on:click=move|_|if let Some(input)=picker.get(){input.click();}>"Choose a file…"</button></div>
        <input node_ref=picker type="file" hidden aria-label="Pet file" accept=".zip,application/zip" on:change=move|_|if let Some(input)=picker.get(){open(a,&input);}/>
        </fieldset></form>}
    };
    let body = move || match a.shown.get() {
        Some(shown) => offered(a, motion, shown),
        None => ask().into_any(),
    };
    view! {{body}{move||a.request.get().then(||view!{<p role="status" class="muted">"Waiting for Drover…"</p>})}
    <p class="muted">{words::MADE_BY_OTHERS}</p>}
    .into_any()
}
