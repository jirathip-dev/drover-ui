mod inspect;
mod issue;
mod pets;

use std::sync::Arc;

use drover_client::RepoStatus;
use drover_client::icons::Icon;
use drover_presentation::pet_settings as words;
use drover_presentation::repos::RepoFilter;
use drover_presentation::{fleet, look, machines};
use gpui::prelude::*;
use gpui::{AnyElement, Div, Image, ImageFormat, Stateful, div, img, px};

use crate::model::controller::{
    ActiveSheet, BacklogSheetState, EventSheetState, InputTarget, LaneTailState, LightboxState, NewIssueState,
    SettingsSheetState, ToastPlace, UiState,
};
use crate::model::fmt::ops::{NormalizedGap, NormalizedSetup, SetupFilter};
use crate::model::fmt::{Tone, fmt_age};
use crate::model::pets::PetsSheetState;
use crate::model::theme::SchemeId;
use crate::model::updater::{AvailableUpdate, BuildInfo, UpdateState};

use super::style::{Layout, Ui, between, chevron, col, host_strip_summary, hsla, row, wrap_row};

macro_rules! edit_sheet {
    ($($name:ident: $sheet:ident($state:ty),)*) => {$(
        pub(crate) fn $name(&mut self, edit: impl FnOnce(&mut $state)) {
            if let Some(ActiveSheet::$sheet(state)) = &mut self.sheet {
                edit(state);
            }
        }
    )*};
}

impl UiState {
    edit_sheet! {
        edit_new_issue: NewIssue(NewIssueState),
        edit_backlog: Backlog(BacklogSheetState),
        edit_event: Event(EventSheetState),
        edit_lane: LaneTail(LaneTailState),
        edit_settings: Settings(SettingsSheetState),
        edit_pets: Pets(PetsSheetState),
    }
}

impl Ui<'_> {
    fn scrim(self, id: &'static str) -> Div {
        let outside = div().absolute().inset_0().id(id).on_click(self.on(|app, cx| {
            cx.stop_propagation();
            app.ui.dismiss();
        }));
        div()
            .absolute()
            .inset_0()
            .occlude()
            .bg(hsla(self.p.scrim))
            .flex()
            .items_center()
            .justify_center()
            .p(px(24.0))
            .child(outside)
    }

    pub(super) fn discard_prompt(self) -> Div {
        let choices = between(8.)
            .child(self.btn("keep-editing", "Keep editing", Tone::Accent, |app, _| {
                app.ui.confirm_discard = false;
            }))
            .child(self.btn("discard", "Discard", Tone::Bad, |app, _| {
                if !app.ui.submitted() {
                    app.ui.close_sheet();
                }
            }));
        let prompt = col(14.)
            .w(px(340.))
            .max_w_full()
            .occlude()
            .p(px(18.))
            .rounded(px(f32::from(look::CARD_RADIUS)))
            .bg(hsla(self.p.bg))
            .child(self.bold("Discard unsaved changes?", 15.))
            .child(choices);
        self.scrim("discard-outside").child(prompt)
    }

    fn sheet_view(self, sheet: &ActiveSheet) -> (Icon, String, Div) {
        match sheet {
            ActiveSheet::Issue(st) => (Icon::Queue, format!("{}#{}", st.repo, st.number), self.issue_sheet(st)),
            ActiveSheet::NewIssue(st) => (Icon::Queue, "New issue".into(), self.new_issue_sheet(st)),
            ActiveSheet::Backlog(st) => (Icon::Inbox, format!("Backlog · {}", st.repo), self.backlog_sheet(st)),
            ActiveSheet::Fleets => (Icon::Repo, "Repositories".into(), self.fleets_sheet()),
            ActiveSheet::View => (Icon::Ops, "View options".into(), self.view_sheet()),
            ActiveSheet::Jobs => (Icon::Jobs, "Jobs".into(), self.jobs_sheet()),
            ActiveSheet::Requests => (Icon::Alert, "Needs you".into(), self.requests_sheet()),
            ActiveSheet::Limits { signed_out_expanded } => {
                let strip = host_strip_summary(self.snap().status.as_ref());
                let strip = strip.into_iter().map(|(label, tone)| self.toned(label, 12., tone));
                let body = col(12.)
                    .child(self.stats_grid())
                    .child(wrap_row(10.).children(strip))
                    .child(self.limits_sheet(signed_out_expanded));
                (Icon::Setup, "Fleet status".into(), body)
            }
            ActiveSheet::Setup { filter, busy } => {
                let title = "Setup · readiness gaps".into();
                (Icon::Setup, title, self.setup_sheet(*filter, *busy))
            }
            ActiveSheet::Event(st) => {
                let title = format!("Event #{} · {}", st.event.seq, st.event.kind);
                (Icon::Events, title, self.event_sheet(st))
            }
            ActiveSheet::LaneTail(st) => (Icon::Lanes, "Lane".into(), self.lane_sheet(st)),
            ActiveSheet::JobDetail { repo, job } => {
                (Icon::Jobs, format!("Job · {repo}/{job}"), self.job_sheet(repo, job))
            }
            ActiveSheet::Settings(st) => (Icon::Settings, "Settings".into(), self.settings_sheet(st)),
            ActiveSheet::Pets(st) => (Icon::Settings, words::TITLE.into(), self.pets_sheet(st)),
            ActiveSheet::AddPet(st) => (Icon::Settings, words::ADD.into(), self.add_pet_sheet(st)),
        }
    }

    pub(super) fn active_sheet(self) -> Option<Div> {
        let sheet = self.s.sheet.as_ref()?;
        let log = matches!(sheet, ActiveSheet::LaneTail(_));
        let width = if matches!(sheet, ActiveSheet::View) { 460. } else { 760. };
        let (icon, title, body) = self.sheet_view(sheet);
        let nested = !self.s.sheet_parents.is_empty();
        let close_label = if nested { "‹ Back" } else { "Close  ⎋" };
        let header = between(8.0)
            .w_full()
            .pad(16., 10.)
            .bg(hsla(self.p.bg))
            .rule(self.p.line)
            .child(
                row(8.)
                    .child(self.icon(icon, Tone::Muted, 16.))
                    .child(self.bold(title, 15.0)),
            )
            .child(self.flat("sheet-close", close_label, Tone::Muted, |app, _| {
                app.ui.dismiss();
            }));
        let content = div()
            .id(("sheet-scroll", self.s.sheet_id))
            .flex_1()
            .min_h(px(0.))
            .when(!log, gpui::StatefulInteractiveElement::overflow_y_scroll)
            .p(px(fleet::SHEET_SPACE))
            .child(body);
        let frame = div()
            .occlude()
            .w(px(width))
            .when(log, |s| s.h(px(730.)))
            .max_w_full()
            .max_h_full()
            .rounded(px(f32::from(look::CARD_RADIUS)))
            .bg(hsla(self.p.bg))
            .border_1()
            .border_color(hsla(self.p.edge))
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(header)
            .children(self.toast(ToastPlace::Sheet))
            .child(content);
        Some(self.scrim("sheet-outside").child(frame))
    }

    pub(super) fn sheet_search(self, placeholder: &'static str) -> Stateful<Div> {
        self.field(
            "sheet-search",
            &self.s.sheet_search,
            placeholder,
            InputTarget::SheetSearch,
        )
    }

    fn fleets_sheet(self) -> Div {
        let query = self.s.sheet_search.trim().to_lowercase();
        let group = |r: &RepoStatus| match r.paused {
            true => "Paused",
            false if fleet::has_work(self.snap(), r) => "Active",
            false => "Idle",
        };
        let several = [RepoFilter::Active, RepoFilter::All].map(|choice| self.repo_group(choice));
        let stack = col(4.)
            .child(self.sheet_search("Find repository"))
            .children(self.soft(several));
        ["Active", "Idle", "Paused"].into_iter().fold(stack, |stack, label| {
            let repos = self.s.known_repos().iter();
            let repos = repos.filter(|r| group(r) == label && r.name.to_lowercase().contains(&query));
            let card = self.soft(repos.map(|repo| self.repo_choice(repo)));
            let heading = card.as_ref().map(|_| self.heading(label, Tone::Muted));
            stack.children(heading).children(card)
        })
    }

    fn repo_group(self, choice: RepoFilter) -> Stateful<Div> {
        let picked = self.s.repo_filter == choice;
        self.list_row(format!("repo-group-{}", choice.label()))
            .child(self.bold(choice.label().to_owned(), 13.0))
            .children(self.tick(picked))
            .on_click(self.on(move |app, _| {
                app.ui.set_repo_filter(choice.clone());
                app.ui.close_sheet();
            }))
    }

    fn tick(self, picked: bool) -> Option<Div> {
        picked.then(|| div().child(self.icon(Icon::Check, Tone::Accent, 14.)))
    }

    fn repo_choice(self, r: &RepoStatus) -> Stateful<Div> {
        let (name, select, paused) = (r.name.clone(), r.name.clone(), r.paused);
        let counts = format!("{} in progress · {} queued", r.in_flight, r.queued);
        let mut meta = vec![r.integration.as_str(), counts.as_str()];
        meta.retain(|value| !value.trim().is_empty());
        let (label, tone) = if paused {
            ("Resume", Tone::Ok)
        } else {
            ("Pause", Tone::Accent)
        };
        let host = machines::repo_host(&r.provider);
        let title = row(6.0)
            .child(self.bold(name.clone(), 13.0))
            .children(host.map(|on| self.badge(format!("repo-host-{name}"), on.icon, on.label, on.spoken)))
            .children(paused.then(|| self.pill("paused", Tone::Muted)))
            .children(self.tick(self.s.selected_repo() == Some(name.as_str())));
        self.list_row(format!("repo-item-{name}"))
            .on_click(self.on(move |app, _| {
                app.ui.select_repo(&select);
                app.ui.close_sheet();
            }))
            .gap(px(8.0))
            .child(col(3.0).child(title).child(self.muted(meta.join(" · "), 11.0)))
            .child(self.btn(format!("flt-pause-{name}"), label, tone, move |app, cx| {
                cx.stop_propagation();
                app.set_repo_paused(&name, !paused);
            }))
    }

    fn setup_sheet(self, filter: SetupFilter, busy: bool) -> Div {
        let setup = self.s.setup_gaps();
        let filters = [
            ("all", SetupFilter::All),
            ("required", SetupFilter::Required),
            ("tool", SetupFilter::Tool),
        ];
        let filters = filters.map(|(label, kind)| {
            self.chip(format!("sf-{label}"), label, filter == kind, move |app, _| {
                if let Some(ActiveSheet::Setup { filter, .. }) = &mut app.ui.sheet {
                    *filter = kind;
                }
            })
        });
        let stack = col(8.0)
            .child(self.setup_header(&setup, busy))
            .child(row(6.0).children(filters));
        if !setup.available {
            return stack.child(self.empty("setup readiness data unavailable"));
        }
        if setup.groups.is_empty() {
            return stack.child(self.empty("all repositories passed setup readiness checks"));
        }
        setup.groups.into_iter().fold(stack, |stack, (repo, _, mut gaps)| {
            gaps.retain(|gap| match filter {
                SetupFilter::All => true,
                SetupFilter::Required => gap.required,
                SetupFilter::Tool => gap.scope == "tool",
            });
            let heading = || self.heading(format!("{repo} ({})", gaps.len()), Tone::Muted);
            stack
                .children((!gaps.is_empty()).then(heading))
                .children(gaps.iter().map(|gap| self.gap_card(gap)))
        })
    }

    fn setup_header(self, setup: &NormalizedSetup, busy: bool) -> Div {
        let scanned = setup
            .scanned_at
            .map_or_default(|ts| format!(" · scanned {} ago", fmt_age(ts, self.now)));
        let summary = format!(
            "{} gaps ({} required, {} optional) across {} repos{scanned}",
            setup.total, setup.required, setup.optional, setup.scanned_repos
        );
        let label = if busy { "refreshing…" } else { "refresh" };
        let refresh = self.toggle("setup-refresh", label, Tone::Accent, [false, busy], |app, _| {
            let sheet_id = app.ui.current_sheet_id();
            if let Some(ActiveSheet::Setup { busy, .. }) = &mut app.ui.sheet
                && !std::mem::replace(busy, true)
            {
                app.backend.refresh_setup(sheet_id);
            }
        });
        between(8.0).child(self.fg(summary, 12.0)).child(refresh)
    }

    fn gap_card(self, gap: &NormalizedGap) -> Div {
        let tone = if gap.required { Tone::Bad } else { Tone::Muted };
        let issue = gap.linked_issue.as_ref().map(|(repo, n)| {
            self.issue_link(
                format!("gap-iss-{}-{n}", gap.id),
                format!("{repo}#{n}"),
                Tone::Accent,
                repo,
                *n,
            )
        });
        let top = wrap_row(6.0)
            .child(self.pill(gap.status, tone))
            .children((!gap.feature.is_empty()).then(|| self.pill(gap.feature.clone(), Tone::Muted)))
            .child(self.fg(gap.gap.clone(), 12.0))
            .children(issue);
        self.card(4., None)
            .child(top)
            .children((!gap.fix.is_empty()).then(|| self.muted(gap.fix.clone(), 11.0)))
    }

    pub(super) fn issue_link(self, id: String, label: String, tone: Tone, repo: &str, n: u64) -> Stateful<Div> {
        let repo = repo.to_owned();
        self.btn(id, label, tone, move |app, _| app.open_issue_detail(&repo, n))
    }

    pub(super) fn lane_link(self, id: String, label: String, tone: Tone, lane: &str) -> Stateful<Div> {
        let lane = lane.to_owned();
        self.btn(id, label, tone, move |app, cx| app.open_lane_tail(&lane, cx))
    }

    fn settings_sheet(self, st: &SettingsSheetState) -> Div {
        col(10.0)
            .child(self.connection_settings(st))
            .child(self.settings_links())
            .child(self.scheme_settings(st.schemes_expanded))
            .child(self.update_settings())
    }

    fn connection_settings(self, st: &SettingsSheetState) -> Div {
        let url_hint = "server URL (http://127.0.0.1:7780)";
        col(6.0)
            .child(self.heading("connection", Tone::Accent))
            .child(self.field("set-url", &st.url, url_hint, InputTarget::SettingsUrl))
            .child(self.token_settings(st))
            .child(self.field(
                "set-actor",
                &st.actor,
                "actor name (desktop)",
                InputTarget::SettingsActor,
            ))
            .children(st.error.as_ref().map(|err| self.failed(err, 11.0)))
            .child(self.btn("set-save", "connect & save", Tone::Ok, |app, cx| {
                app.submit_settings(cx);
            }))
    }

    fn token_settings(self, st: &SettingsSheetState) -> Div {
        let same_origin = drover_client::same_server_origin(self.s.effective_server_url(), &st.url);
        let placeholder = match (same_origin, self.s.active_token().is_some(), st.clear_token) {
            (false, ..) => "bearer token for new server (optional, session-only)",
            (_, true, true) => "bearer token (will be cleared on connect)",
            (_, true, false) => "bearer token (set for this server — type to replace)",
            _ => "bearer token (optional, session-only)",
        };
        let clearable = self.s.token_for_url(&st.url).is_some() && st.token.trim().is_empty();
        let (label, tone) = if st.clear_token {
            ("keep token", Tone::Muted)
        } else {
            ("clear token", Tone::Accent)
        };
        let field = self.field("set-token", &st.token, placeholder, InputTarget::SettingsToken);
        row(6.0).child(div().flex_1().child(field)).children(clearable.then(|| {
            self.toggle("set-token-clear", label, tone, [st.clear_token, false], |app, _| {
                app.ui.edit_settings(|form| form.clear_token ^= true);
            })
        }))
    }

    fn settings_links(self) -> Div {
        let gaps = format!("setup · {} gaps →", self.s.setup_gaps().total);
        let pets = self.snap().pets.is_some().then(|| {
            self.btn(
                "set-open-pets",
                format!("{} →", words::TITLE),
                Tone::Accent,
                |app, _| {
                    app.ui.open_sheet(ActiveSheet::Pets(PetsSheetState::default()));
                },
            )
        });
        wrap_row(8.0)
            .children(pets)
            .child(self.btn("set-open-limits", "Limits & usage →", Tone::Accent, |app, _| {
                app.ui.open_sheet(ActiveSheet::limits());
            }))
            .child(self.btn("set-open-setup", gaps, Tone::Accent, |app, _| {
                app.ui.open_sheet(ActiveSheet::setup());
            }))
    }

    fn scheme_settings(self, open: bool) -> Div {
        let current = self.s.prefs.scheme;
        let toggle = self
            .bold(format!("{} colour scheme · {}", chevron(open), current.label()), 12.0)
            .text_color(hsla(self.p.accent))
            .id("set-schemes-toggle")
            .cursor_pointer()
            .on_click(self.on(|app, _| app.ui.edit_settings(|form| form.schemes_expanded ^= true)));
        let schemes = SchemeId::ALL.map(|scheme| {
            self.chip(
                format!("sch-{}", scheme.id()),
                scheme.label(),
                current == scheme,
                move |app, _| {
                    app.ui.prefs.scheme = scheme;
                    app.persist_prefs();
                },
            )
        });
        col(6.0)
            .child(toggle)
            .children(open.then(|| wrap_row(6.0).children(schemes)))
    }

    fn update_settings(self) -> Div {
        let build = BuildInfo::current().display_version();
        let heading = between(8.0)
            .child(self.heading("app updates", Tone::Accent))
            .child(self.pill(format!("v{build}"), Tone::Muted));
        col(6.0)
            .pt(px(8.0))
            .border_t_1()
            .border_color(hsla(self.p.line))
            .child(heading)
            .child(self.update_status())
    }

    fn update_status(self) -> Div {
        let check =
            |id: &'static str, label: &'static str| self.btn(id, label, Tone::Accent, |app, _| app.check_for_updates());
        let note = |msg: String, tone| between(8.0).child(self.toned(msg, 11.0, tone));
        match &self.s.update {
            UpdateState::Idle => note("checks GitHub Releases (jirathip-dev/drover-ui)".into(), Tone::Muted)
                .child(check("upd-check", "check for updates")),
            UpdateState::Checking => note("checking GitHub Releases…".into(), Tone::Muted),
            UpdateState::UpToDate { latest_tag } => {
                let tag = latest_tag.as_ref().map_or_default(|tag| format!(" ({tag})"));
                note(format!("✓ up to date{tag}"), Tone::Ok).child(check("upd-recheck", "check again"))
            }
            UpdateState::Available(update) => self.available_update(update),
            UpdateState::Installing { tag, stage } => {
                note(format!("updating to {tag}: {}", stage.label()), Tone::Muted)
            }
            UpdateState::Restarting { tag } => note(format!("✓ installed {tag}, relaunching…"), Tone::Ok),
            UpdateState::Error(msg) => col(6.0).child(self.failed(msg, 11.0)).child(
                div()
                    .flex()
                    .flex_row()
                    .justify_end()
                    .child(check("upd-retry", "retry check")),
            ),
        }
    }

    fn available_update(self, update: &AvailableUpdate) -> Div {
        let target = update.clone();
        let label = format!("update available: {}", update.tag);
        let actions = row(6.0)
            .child(self.chip("upd-install", "install & relaunch", true, move |app, _| {
                app.install_update(&target);
            }))
            .child(self.btn("upd-recheck-avail", "recheck", Tone::Muted, |app, _| {
                app.check_for_updates();
            }));
        between(8.0).child(self.toned(label, 12.0, Tone::Accent)).child(actions)
    }

    pub(super) fn lightbox(self, lb: &LightboxState) -> Div {
        let name = lb.current_image().unwrap_or("image");
        let count = format!("{} ({}/{})", name, lb.index + 1, lb.images.len().max(1));
        let single = lb.images.len() <= 1;
        let step = |id: &'static str, label: &'static str, delta| {
            self.toggle(id, label, None, [false, single], move |app, _| app.step_lightbox(delta))
        };
        let controls = row(6.0)
            .child(step("lb-prev", "←", -1))
            .child(step("lb-next", "→", 1))
            .child(self.btn("lb-close", "close", Tone::Muted, |app, _| app.ui.lightbox = None));
        let frame = self
            .card(10., None)
            .occlude()
            .w(px(760.0))
            .max_w_full()
            .max_h_full()
            .child(between(8.0).child(self.fg(count, 12.0)).child(controls))
            .child(self.lightbox_body(lb, name));
        self.scrim("lightbox-outside").child(frame)
    }

    fn lightbox_body(self, lb: &LightboxState, name: &str) -> AnyElement {
        if lb.loading {
            return self.empty("loading attachment…").into_any_element();
        }
        if let Some(err) = &lb.error {
            return self.failed(err, 12.0).into_any_element();
        }
        let Some(bytes) = lb.loaded.get(name) else {
            return self.empty("no image bytes loaded").into_any_element();
        };
        img(Arc::new(Image::from_bytes(image_format(bytes, name), bytes.clone())))
            .w_full()
            .h(px(420.0))
            .max_h_full()
            .object_fit(gpui::ObjectFit::Contain)
            .into_any_element()
    }
}

pub(super) fn image_format(bytes: &[u8], name: &str) -> ImageFormat {
    match bytes {
        [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', ..] => ImageFormat::Png,
        [0xff, 0xd8, 0xff, ..] => ImageFormat::Jpeg,
        [b'G', b'I', b'F', b'8', ..] => ImageFormat::Gif,
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => ImageFormat::Webp,
        _ if name.to_ascii_lowercase().ends_with(".svg") => ImageFormat::Svg,
        _ => ImageFormat::Png,
    }
}
