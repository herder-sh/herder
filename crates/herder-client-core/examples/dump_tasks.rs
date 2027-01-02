// Throwaway: prints the hub's `list_tasks` answer for this device's profile. Not committed.
use herder_client_core::Client;
use herder_protocol::{CommandBody, HostId};

#[tokio::main]
async fn main() {
    let dir = std::env::args().nth(1).unwrap();
    let hub = std::env::args().nth(2).unwrap();
    let client = Client::open(dir, "board-check".into()).unwrap();
    let answer = tokio::time::timeout(
        std::time::Duration::from_secs(90),
        client.send(HostId::new(hub), CommandBody::ListTasks),
    )
    .await
    .unwrap()
    .unwrap();
    println!("{}", serde_json::to_string_pretty(&answer).unwrap());
}
