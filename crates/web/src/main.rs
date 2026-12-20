#[cfg(target_arch = "wasm32")]
mod client;

#[cfg(target_arch = "wasm32")]
fn main() {
    cormac_ui::run(client::Browser::default());
}
#[cfg(not(target_arch = "wasm32"))]
fn main() {
    eprintln!("Run ./scripts/build-web.sh and launch Cormac with --web.");
}
