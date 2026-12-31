use super::{App, Icon, badge, contains, filter, fleet, icon, machines, ops, rows_or, section};
use drover_presentation::repos::RepoFilter;
use leptos::prelude::*;

fn tick(picked: bool) -> Option<AnyView> {
    picked.then(|| icon(Icon::Check).into_any())
}
fn repo_group(a: App, choice: RepoFilter) -> impl IntoView {
    let label = choice.label().to_owned();
    let current = choice.clone();
    let picked = Memo::new(move |_| a.repo.with(|v| *v == current));
    view! {<button class="link" aria-current=move||picked.get().then_some("true") on:click=move|_|a.select_repo(choice.clone())>
    {label}{move||tick(picked.get())}</button>}
}
pub(super) fn page(a: App) -> AnyView {
    let query = RwSignal::new(String::new());
    view!{{filter(query,"Filter repositories")}
        <div class="actions">{repo_group(a,RepoFilter::Active)}{repo_group(a,RepoFilter::All)}</div>
        {move||a.read(|s|{
            let q=query.get();
            let group = |r:&drover_client::RepoStatus| if r.paused {"Paused"} else if fleet::has_work(s,r) {"Active"} else {"Idle"};
            let sections=["Active","Idle","Paused"].into_iter().filter_map(|label| {
                let rows=s.status.iter().flat_map(|v|&v.repos).filter(|r|group(r)==label&&contains(&r.name,&q)).map(|r|{
                    let choice=RepoFilter::One(r.name.clone());
                    let picked=a.repo.with(|v|*v==choice);
                    let info=format!("{} queued · {} in flight · {} slots · {} asks · {} unlinked PRs",r.queued,r.in_flight,r.effective_cap,r.open_asks,r.external_prs.len());
                    view!{<div class="split item"><button class="stretch" aria-current=picked.then_some("true") on:click=move|_|a.select_repo(choice.clone())>
                        <b>{icon(Icon::Repo)}{r.name.clone()}{tick(picked)}</b>{machines::repo_host(&r.provider).map(badge)}<small>{info}</small></button>{ops::pause(a,&r.name,r.paused)}</div>}.into_any()
                }).collect();
                section(view!{<h3>{label}</h3>},rows)
            }).collect();
            rows_or(sections,"No matching repositories")
        })}
    }.into_any()
}
