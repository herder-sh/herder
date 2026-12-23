//! Local only, for screenshots: waits for a login as the client named.
use herder_client_core::{Client, FleetMachine};
#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = std::env::temp_dir().join(format!("wexx2asa-login-{}", std::process::id()));
    let client = Client::open(dir.to_str().unwrap().to_owned(), args[2].clone()).unwrap();
    let at = FleetMachine::at(vec![args[0].clone()], args[1].clone());
    let done = client.log_in(at, |code, _| println!("{code}")).await;
    eprintln!("{:?}", done.map(|m| m.name).map_err(|e| e.to_string()));
}
