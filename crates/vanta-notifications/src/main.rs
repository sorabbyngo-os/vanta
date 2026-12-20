fn main() {
    if let Err(error) = vanta_notifications::run() {
        eprintln!("vanta-notifications: {error}");
        std::process::exit(1);
    }
}
