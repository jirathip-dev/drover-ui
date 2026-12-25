use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use drover_client::ClientConfig;
use drover_presentation::pets::built_in;
use tokio::net::TcpListener;
use tokio::sync::mpsc::UnboundedReceiver;

use super::backend::{BackendEvent, DesktopBackend, SessionEvent};
use super::config::{LaunchOverrides, Prefs};
use super::controller::{ActiveSheet, UiState};
use super::pets::{AddPetState, PetsSheetState};
use super::tests::{mock_board_routes, mock_ops_routes, test_rt};

#[path = "../../../drover-client/tests/pet_server.rs"]
#[allow(dead_code, reason = "shared harness: each test target uses a subset")]
mod pet_server;
use pet_server::{NO_FILE, NOT_TWO_FILES, PetServer, pet_zip, zip};

struct Desk {
    ui: UiState,
    backend: DesktopBackend,
    rx: UnboundedReceiver<SessionEvent>,
    server: Arc<PetServer>,
}

impl Desk {
    async fn open(old: bool) -> Self {
        let server = Arc::new(PetServer::default());
        let mut app = mock_board_routes().merge(mock_ops_routes());
        if !old {
            app = app.merge(server.router());
        }
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let url = format!("http://{}", listener.local_addr().expect("addr"));
        tokio::spawn(async move { drop(axum::serve(listener, app).await) });
        let backend = DesktopBackend::connect(ClientConfig::new(url), None, 24).expect("backend");
        let mut desk = Self {
            ui: UiState::new(Prefs::default(), LaunchOverrides::default(), None),
            rx: backend.take_event_receiver().expect("events"),
            backend,
            server,
        };
        desk.until(|ui| ui.board.snapshot.status.is_some()).await;
        desk
    }

    async fn until(&mut self, done: impl Fn(&UiState) -> bool) {
        let wait = async {
            while !done(&self.ui) {
                let event = self.rx.recv().await.expect("backend is gone").event;
                if let BackendEvent::PetFileRead { sheet_id, result } = event {
                    if let Some(source) = self.ui.show_pet_file(sheet_id, result) {
                        self.backend.add_pet(sheet_id, source);
                    }
                } else {
                    self.ui.apply_backend_event(event);
                }
                if let Some(id) = self.ui.unwanted_pet.take() {
                    self.backend.remove_pet(id);
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(15), wait)
            .await
            .expect("timed out");
    }

    fn pets(&mut self) {
        self.ui.open_sheet(ActiveSheet::Pets(PetsSheetState {
            agent: "codex".into(),
            ..PetsSheetState::default()
        }));
    }

    fn form(&mut self) -> &mut AddPetState {
        match &mut self.ui.sheet {
            Some(ActiveSheet::AddPet(form)) => form,
            other => panic!("expected Add a pet, got {other:?}"),
        }
    }

    fn send_link(&mut self, link: &str) {
        self.form().link = link.into();
        let (sheet_id, source) = self.ui.begin_pet_link().expect("ready to send");
        self.backend.add_pet(sheet_id, source);
    }

    fn pick(&self, zip: &[u8]) -> tempdir::File {
        let file = tempdir::File::new(zip);
        self.backend.read_pet_file(self.ui.sheet_id, file.0.clone());
        file
    }
}

mod tempdir {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    pub struct File(pub PathBuf);

    impl File {
        pub fn new(bytes: &[u8]) -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let name = format!(
                "drover-pet-{}-{}.zip",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::SeqCst)
            );
            let path = std::env::temp_dir().join(name);
            std::fs::write(&path, bytes).expect("write pet");
            Self(path)
        }
    }

    impl Drop for File {
        fn drop(&mut self) {
            drop(std::fs::remove_file(&self.0));
        }
    }
}

fn pet_of(ui: &UiState, agent: &str) -> Option<String> {
    Some(ui.pet_settings()?.agent(agent)?.picture.id.clone())
}

fn on_shelf(ui: &UiState, id: &str) -> bool {
    ui.pet_settings()
        .is_some_and(|settings| settings.shelf.iter().any(|pet| pet.id == id))
}

#[test]
fn an_old_server_shows_no_pets_part() {
    let rt = test_rt();
    let desk = rt.block_on(async {
        let desk = Desk::open(true).await;
        assert_eq!(desk.ui.pet_settings(), None);
        desk
    });
    drop(desk);
}

#[test]
fn a_chosen_pet_shows_on_open_screens_and_a_removed_one_gives_its_agent_back() {
    let rt = test_rt();
    let desk = rt.block_on(async {
        let mut desk = Desk::open(false).await;
        desk.pets();
        assert_eq!(desk.ui.press_pet("horse"), None);
        assert!(!desk.ui.pets_busy, "the same pet changes nothing");
        desk.ui.open_sheet(ActiveSheet::AddPet(AddPetState::default()));
        let file = desk.pick(&pet_zip("fox", "Fox", built_in("horse")));
        desk.until(UiState::has_edits).await;
        assert!(desk.server.writes().is_empty(), "nothing is sent before a yes");
        assert_eq!(
            desk.form().shown.as_ref().map(|shown| shown.offer.name.as_str()),
            Some("Fox")
        );
        let (sheet_id, source) = desk.ui.accept_pet().expect("a file to send");
        assert!(desk.ui.submitted() && desk.ui.accept_pet().is_none());
        desk.server.cut_off.store(true, Ordering::SeqCst);
        desk.backend.add_pet(sheet_id, source);
        desk.until(|ui| on_shelf(ui, "fox") && matches!(ui.sheet, Some(ActiveSheet::Pets(_))))
            .await;
        drop(file);

        let (agent, pet) = desk.ui.press_pet("fox").expect("a change");
        assert_eq!((agent.as_str(), pet.as_str()), ("codex", "fox"));
        assert_eq!(desk.ui.press_pet("drop"), None, "one change at a time");
        desk.backend.choose_pet(agent, pet);
        desk.until(|ui| pet_of(ui, "codex").as_deref() == Some("fox") && !ui.pets_busy)
            .await;

        if let Some(ActiveSheet::Pets(sheet)) = &mut desk.ui.sheet {
            sheet.removing = true;
        }
        assert_eq!(desk.ui.press_pet("horse"), None);
        assert_eq!(desk.ui.asked_removal(), None, "our own pets stay");
        assert_eq!(desk.ui.press_pet("fox"), None);
        let (_, asked) = desk.ui.asked_removal().expect("a question");
        assert!(asked.detail.starts_with("Codex uses it now"), "{}", asked.detail);
        desk.ui.dismiss();
        assert!(desk.ui.asked_removal().is_none() && on_shelf(&desk.ui, "fox"));
        assert_eq!(desk.ui.press_pet("fox"), None);
        let id = desk.ui.confirm_removal().expect("a yes");
        desk.backend.remove_pet(id);
        desk.until(|ui| !on_shelf(ui, "fox")).await;
        assert_eq!(pet_of(&desk.ui, "codex").as_deref(), Some("horse"));
        desk
    });
    drop(desk);
}

#[test]
fn a_refused_link_or_file_shows_drovers_own_reason() {
    let rt = test_rt();
    let desk = rt.block_on(async {
        let mut desk = Desk::open(false).await;
        desk.pets();
        desk.ui.open_sheet(ActiveSheet::AddPet(AddPetState::default()));
        assert!(desk.ui.begin_pet_link().is_none(), "an empty link is not sent");
        desk.send_link("https://example.com/page");
        desk.until(|ui| !ui.pets_busy).await;
        assert_eq!(desk.form().error.as_deref(), Some(NO_FILE));
        let _file = desk.pick(&zip(&[("a.txt", b"a")]));
        let refused = |ui: &UiState| matches!(&ui.sheet, Some(ActiveSheet::AddPet(form)) if form.error.as_deref() == Some(NOT_TWO_FILES));
        desk.until(refused).await;
        let _large = desk.pick(&vec![0; (16 << 20) + 1]);
        desk.until(|ui| !refused(ui)).await;
        assert!(desk.form().error.as_deref().is_some_and(|error| error.contains("larger than 16 MB")));
        desk
    });
    drop(desk);
}

#[test]
fn a_pet_from_a_link_stays_only_after_a_yes() {
    let rt = test_rt();
    let desk = rt.block_on(async {
        let mut desk = Desk::open(false).await;
        desk.pets();
        desk.ui.open_sheet(ActiveSheet::AddPet(AddPetState::default()));
        desk.send_link("https://pets.example/owl");
        desk.until(|ui| !ui.pets_busy).await;
        desk.ui.dismiss();
        assert!(desk.ui.confirm_discard, "leaving asks first");
        desk.ui.close_sheet();
        let id = desk.ui.unwanted_pet.take().expect("a pet to remove again");
        desk.backend.remove_pet(id);
        desk.until(|ui| ui.pets_busy || ui.toast.current().is_some()).await;
        assert!(!desk.server.list().to_string().contains("owl"));

        desk.ui.open_sheet(ActiveSheet::AddPet(AddPetState::default()));
        desk.server.cut_off.store(true, Ordering::SeqCst);
        desk.send_link("https://pets.example/elk");
        desk.until(|ui| !ui.pets_busy).await;
        assert!(
            desk.form()
                .error
                .as_deref()
                .is_some_and(|error| error.contains("may still have added the pet"))
        );
        desk.server.cut_off.store(false, Ordering::SeqCst);
        desk.send_link("https://pets.example/owl");
        desk.until(|ui| !ui.pets_busy).await;
        assert!(desk.ui.accept_pet().is_none());
        assert!(matches!(desk.ui.sheet, Some(ActiveSheet::Pets(_))) && desk.ui.unwanted_pet.is_none());
        desk.until(|ui| on_shelf(ui, "owl")).await;
        desk
    });
    drop(desk);
}
