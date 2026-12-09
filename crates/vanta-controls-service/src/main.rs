mod server;
mod service;

fn main() {
    if let Err(error) = server::run_server() {
        eprintln!("vanta-controls-service: {error}");
        std::process::exit(1);
    }
}
