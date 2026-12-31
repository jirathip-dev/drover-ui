use super::{App, BTreeMap, Sheet, alerts, asks, opens, pets_page, pressed, save};
use leptos::prelude::*;

pub(super) fn page(a: App) -> AnyView {
    view!{
        <h3>"Appearance"</h3>
        <div class="actions">{[("system","System"),("clean-light","Light"),("clean-dark","Dark")].into_iter().map(|(k,label)|
            pressed(label,move||a.appearance.get()==k,move||a.appearance.set(k.to_owned()))
        ).collect_view()}</div>
        <h3>"Alerts"</h3>
        {alerts::control(a)}
        <label>"Snooze requests for "<select aria-label="Snooze requests" prop:value=move||a.snooze_minutes.get().to_string() on:change=move|e|{
            let minutes=event_target_value(&e).parse::<u32>().unwrap_or(15).clamp(1,1440);
            a.snooze_minutes.set(minutes);save("snooze-mins",&minutes.to_string());
        }>{[5,15,30,60,120,240,480,1440].map(|n|view!{<option value=n>{n}" minutes"</option>}).collect_view()}</select></label>
        <button on:click=move|_|asks::snooze(a,BTreeMap::clear)>"Clear snoozes"</button>
        {pets_page::entry(a)}
        <h3>"Fleet"</h3>
        <div class="actions">{opens(a,Sheet::Limits,"Limits and quotas")}{opens(a,Sheet::Setup,"Setup and readiness")}</div>
        <h3>"Shortcuts"</h3>
        <p>"1–3 switch tabs · 4 opens Jobs · / searches · Esc closes · ← and → browse attachments"</p>
        <small>"Install Drover from your browser’s app menu or choose Share → Add to Home Screen on iPhone."</small>
    }.into_any()
}
