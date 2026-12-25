use super::*;

#[kani::proof]
fn verify_normalize_done_hours_idempotent_and_closed() {
    let hours: u64 = kani::any();
    let norm = normalize_done_hours(hours);
    assert!(matches!(norm, 24 | 72 | 168));
    assert_eq!(normalize_done_hours(norm), norm);
    if matches!(hours, 24 | 72 | 168) {
        assert_eq!(norm, hours);
    }
}

fn assert_sanitized(url: &str, actor: &str) {
    let mut prefs = Prefs {
        server_url: url.to_owned(),
        actor: actor.to_owned(),
        done_hours: kani::any(),
        ..Prefs::default()
    };
    prefs.sanitize();
    let blank = |raw: &str| raw.is_empty() || raw == " ";
    assert_eq!(prefs.server_url, if blank(url) { DEFAULT_SERVER_URL } else { url });
    assert_eq!(prefs.actor, if blank(actor) { DEFAULT_ACTOR } else { actor });
    assert!(matches!(prefs.done_hours, 24 | 72 | 168));

    let (once_url, once_actor, once_hours) = (prefs.server_url.clone(), prefs.actor.clone(), prefs.done_hours);
    prefs.sanitize();
    assert_eq!(prefs.server_url, once_url);
    assert_eq!(prefs.actor, once_actor);
    assert_eq!(prefs.done_hours, once_hours);
}

#[kani::proof]
#[kani::unwind(24)]
fn verify_prefs_sanitize_restores_blank_fields_and_is_idempotent() {
    assert_sanitized("", "me");
    assert_sanitized(" ", "");
    assert_sanitized("h:1", " ");
    assert_sanitized("h:1", "me");
}
