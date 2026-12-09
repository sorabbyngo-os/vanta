mod service;

fn main() {
    if let Err(error) = service::run() {
        eprintln!("vanta-controls-service: {error}");
        std::process::exit(1);
    }
}
