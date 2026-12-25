use std::sync::Arc;
use std::sync::atomic::Ordering;

use drover_client::{ClientConfig, ClientError, DroverClient, Pet, PetSource};
use drover_presentation::pets::built_in;
use tokio::net::TcpListener;

#[path = "pet_server.rs"]
mod pet_server;
use pet_server::{NO_FILE, NOT_TWO_FILES, PetServer, pet_zip, zip};

async fn start() -> (DroverClient, Arc<PetServer>) {
    let server = Arc::new(PetServer::default());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let app = server.router();
    tokio::spawn(async move { axum::serve(listener, app).await.ok() });
    (DroverClient::new(ClientConfig::new(url)).unwrap(), server)
}

fn link(link: &str) -> PetSource {
    PetSource::Link(link.into())
}

fn file(id: Option<&str>) -> PetSource {
    PetSource::File {
        id: id.map(Into::into),
        zip: pet_zip("fox", "Fox", built_in("horse")),
    }
}

fn why(result: Result<Pet, ClientError>) -> String {
    result.unwrap_err().to_string()
}

#[tokio::test]
async fn pets_are_chosen_added_and_removed_with_the_new_list_each_time() {
    let (client, server) = start().await;
    let fox = client.add_pet(file(None), &[]).await.unwrap();
    assert_eq!((fox.id.as_str(), fox.name.as_str()), ("fox", "Fox"));
    let owl = client.add_pet(link(" https://pets.example/owl\n"), &[]).await.unwrap();
    assert_eq!(owl.id, "owl");
    let list = client.choose_pet("codex", "fox").await.unwrap();
    assert_eq!(list.agents.get("codex").map(String::as_str), Some("fox"));
    let list = client.remove_pet("fox").await.unwrap();
    assert_eq!(list.agents.get("codex").map(String::as_str), Some("horse"));
    assert!(list.pets.iter().all(|pet| pet.id != "fox"));
    let sent = pet_zip("fox", "Fox", built_in("horse")).len();
    let writes = [
        format!("file {sent}"),
        "link https://pets.example/owl".into(),
        "choose codex fox".into(),
        "remove fox".into(),
    ];
    assert_eq!(server.writes(), writes);
}

#[tokio::test]
async fn drovers_own_reason_comes_back_when_it_refuses() {
    let (client, _) = start().await;
    assert_eq!(
        why(client.add_pet(link("https://example.com/page"), &[]).await),
        NO_FILE
    );
    let odd = PetSource::File {
        id: None,
        zip: zip(&[("pet.json", b"{}")]),
    };
    assert_eq!(why(client.add_pet(odd, &[]).await), NOT_TWO_FILES);
    let gone = client.choose_pet("codex", "gone").await.unwrap_err();
    assert_eq!(gone.to_string(), "no pet `gone`");
    let own = client.remove_pet("horse").await.unwrap_err();
    assert_eq!(own.to_string(), "`horse` comes with Drover");
    for odd in ["", "..", "a/b"] {
        assert!(
            matches!(client.remove_pet(odd).await, Err(ClientError::BadUrl { .. })),
            "{odd}"
        );
        assert!(
            matches!(client.choose_pet(odd, "fox").await, Err(ClientError::BadUrl { .. })),
            "{odd}"
        );
    }
}

#[tokio::test]
async fn a_lost_connection_finds_the_added_file_or_says_that_it_does_not_know() {
    let (client, server) = start().await;
    server.cut_off.store(true, Ordering::SeqCst);
    let unsure = why(client.add_pet(link("https://pets.example/owl"), &[]).await);
    assert!(unsure.contains("may still have added the pet"), "{unsure}");
    let known = client.pets().await.unwrap().pets;
    let found = client.add_pet(file(Some("fox")), &known).await.unwrap();
    assert_eq!(found.name, "Fox");

    server.lose_it.store(true, Ordering::SeqCst);
    client.remove_pet("fox").await.unwrap();
    assert_eq!(why(client.add_pet(file(Some("fox")), &[]).await), unsure);
    let theirs = [Pet {
        id: "fox".into(),
        ..Pet::default()
    }];
    server.lose_it.store(false, Ordering::SeqCst);
    assert_eq!(why(client.add_pet(file(Some("fox")), &theirs).await), unsure);
}
