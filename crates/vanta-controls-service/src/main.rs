mod server;
mod service;
mod speaker_test;

fn main() {
    if let Err(error) = server::run_server() {
        eprintln!("vanta-controls-service: {error}");
        std::process::exit(1);
    }
}
