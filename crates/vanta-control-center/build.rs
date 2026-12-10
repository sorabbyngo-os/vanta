fn main() {
    pkg_config::Config::new()
        .probe("gtk4-layer-shell-0")
        .expect("GTK4 Layer Shell development files are required");

    println!("cargo:rerun-if-changed=build.rs");
}
